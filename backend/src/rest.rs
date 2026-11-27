use super::*;
use axum::{http::StatusCode, response::{IntoResponse, Response}, Json};

#[derive(Debug)]
pub(crate) struct ApiError(pub StatusCode, pub String);
pub(crate) type ApiResult<T> = Result<T, ApiError>;
impl From<String> for ApiError {
    fn from(message: String) -> Self {
        let status = if message.contains("不存在") { StatusCode::NOT_FOUND }
            else if message.contains("引用") || message.contains("后台任务") || message.contains("生成任务") || message.contains("FOREIGN KEY") { StatusCode::CONFLICT }
            else { StatusCode::BAD_REQUEST };
        Self(status, message)
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response { (self.0, Json(json!({"error":self.1}))).into_response() }
}
fn bad(message: &str) -> ApiError { ApiError(StatusCode::BAD_REQUEST, message.into()) }
fn missing() -> ApiError { ApiError(StatusCode::NOT_FOUND, "资源不存在".into()) }
fn sql_error(error: rusqlite::Error) -> ApiError {
    if let rusqlite::Error::SqliteFailure(ref code, _) = error {
        if code.code == rusqlite::ErrorCode::ConstraintViolation { return ApiError(StatusCode::CONFLICT, error.to_string()); }
    }
    ApiError(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}
fn validate_timelines(value: &Value) -> ApiResult<()> {
    let timelines = value.as_array().ok_or_else(|| bad("时间线必须是数组"))?;
    let mut timeline_ids = std::collections::HashSet::new();
    for timeline in timelines {
        let id = timeline["id"].as_str().filter(|id| !id.trim().is_empty()).ok_or_else(|| bad("时间线 ID 无效"))?;
        if !timeline_ids.insert(id) { return Err(bad("时间线 ID 不能重复")); }
        if timeline["title"].as_str().map_or(true, |title| title.trim().is_empty()) { return Err(bad("时间线名称不能为空")); }
        if !timeline["description"].is_string() { return Err(bad("时间线说明必须是文本")); }
        let entries = timeline["entries"].as_array().ok_or_else(|| bad("时间点必须是数组"))?;
        let mut entry_ids = std::collections::HashSet::new();
        for entry in entries {
            let id = entry["id"].as_str().filter(|id| !id.trim().is_empty()).ok_or_else(|| bad("时间点 ID 无效"))?;
            if !entry_ids.insert(id) { return Err(bad("同一时间线中的时间点 ID 不能重复")); }
            if entry["time"].as_str().map_or(true, |time| time.trim().is_empty()) { return Err(bad("请填写时间点的时间")); }
            let events = entry["events"].as_array().filter(|events| !events.is_empty()).ok_or_else(|| bad("每个时间点至少需要一个事件"))?;
            let mut event_ids = std::collections::HashSet::new();
            for event in events {
                let id = event["id"].as_str().filter(|id| !id.trim().is_empty()).ok_or_else(|| bad("事件 ID 无效"))?;
                if !event_ids.insert(id) { return Err(bad("同一时间点中的事件 ID 不能重复")); }
                if event["content"].as_str().map_or(true, |content| content.trim().is_empty()) { return Err(bad("事件内容不能为空")); }
            }
        }
    }
    Ok(())
}
fn table(resource: &str) -> ApiResult<&'static str> {
    match resource { "assets"=>Ok("assets"),"media"=>Ok("media"),"episodes"=>Ok("episodes"),"scenes"=>Ok("scenes"),"clips"=>Ok("clips"),"prompts"=>Ok("prompts"),"screenplays"=>Ok("screenplays"),_=>Err(missing()) }
}
fn rows(c: &Connection, table: &str, id: Option<i64>) -> ApiResult<Vec<Value>> {
    // table is selected exclusively by table(), never interpolated from a request.
    let condition = if table == "media" { "deleted_at IS NULL AND purged_at IS NULL" } else { "1=1" };
    let mut q = c.prepare(&format!("SELECT * FROM {table} WHERE {condition} AND (?1 IS NULL OR id=?1) ORDER BY id" )).map_err(sql_error)?;
    let names: Vec<String> = q.column_names().iter().map(|v|v.to_string()).collect();
    let result = q.query_map([id], |row| {
        let mut value = json!({});
        for (i,name) in names.iter().enumerate() {
            value[name] = match row.get_ref(i)? {
                rusqlite::types::ValueRef::Null=>Value::Null,
                rusqlite::types::ValueRef::Integer(n)=>json!(n),
                rusqlite::types::ValueRef::Real(n)=>json!(n),
                rusqlite::types::ValueRef::Text(s)=>json!(String::from_utf8_lossy(s)),
                rusqlite::types::ValueRef::Blob(_)=>Value::Null,
            };
        }
        Ok(value)
    }).map_err(sql_error)?.collect::<Result<Vec<_>,_>>().map_err(sql_error);
    result
}
fn enrich(c: &Connection, resource: &str, mut value: Value) -> ApiResult<Value> {
    let id=value["id"].as_i64().unwrap();
    if resource=="assets" {
        value["enabled"]=json!(value["enabled"].as_i64().unwrap_or(1)!=0);
        value["audios"]=json!(role_audios(c,id)?);
        value["images"]=json!(asset_images(c,id,opti(&value,"design_media_id"))?);
    } else if resource=="clips" {
        for key in ["first","last","reference","video"] {value[format!("{key}_media")]=json!(media(c,opti(&value,&format!("{key}_media_id"))));}
        value["videos"]=json!(clip_videos(c,id)?);
        value["generation_options"]=clip_options(c,id)?;
        value["script"]=clip_script(c,id)?;
    } else if resource=="scenes" {
        let clips=episode_clips(c,intv(&value,"episode_id")?)?;
        value=enrich_scene(c,value,&clips)?;
    } else if resource=="episodes" {
        value["storyboard"]=storyboard::load(c,id)?;
        value["cover_media"]=json!(media(c,opti(&value,"cover_media_id")));
        value["final_video_media"]=json!(media(c,opti(&value,"final_video_media_id")));
        let clips=episode_clips(c,id)?;
        let mut scenes=rows(c,"scenes",None)?.into_iter().filter(|s|s["episode_id"]==id)
            .map(|s|enrich_scene(c,s,&clips)).collect::<ApiResult<Vec<_>>>()?;
        scenes.sort_by_key(|s|s["sort_order"].as_i64().unwrap_or(0));
        value["scenes"]=json!(scenes);
        value["clips"]=json!(clips);
        value["playback_units"]=json!(scenes::episode_playback_units(c,id)?);
    }
    Ok(value)
}
fn episode_clips(c: &Connection, episode: i64) -> ApiResult<Vec<Value>> {
    scenes::clip_order(c,episode)?.into_iter().map(|(id,_)|get(c,"clips",id)).collect()
}
fn enrich_scene(c: &Connection, mut value: Value, clips: &[Value]) -> ApiResult<Value> {
    let id=intv(&value,"id")?;
    let clips:Vec<_>=clips.iter().filter(|clip|clip["scene_id"]==id).collect();
    value["sort_order"]=clips.first().map(|clip|clip["sort_order"].clone()).unwrap_or(json!(0));
    value["clips"]=json!(clips);
    for (field,default) in [("reference_media_ids",json!([])),("reference_audio_media_ids",json!([])),("generation_options",json!({}))] {
        value[field]=value[field].as_str().and_then(|raw|serde_json::from_str(raw).ok()).unwrap_or(default);
    }
    value["video_media"]=json!(media(c,opti(&value,"video_media_id")));
    value["videos"]=json!(scenes::videos(c,id)?);
    Ok(value)
}
pub(super) fn list_episodes(c: &Connection) -> Result<Vec<Value>,String> {
    let mut episodes=rows(c,"episodes",None).map_err(|e|e.1)?;
    episodes.sort_by_key(|episode|episode["sort_order"].as_i64().unwrap_or(0));
    episodes.into_iter().map(|episode|enrich(c,"episodes",episode).map_err(|e|e.1)).collect()
}

pub(super) fn production_page(
    state: &AppState, pid: &str, resource: &str, filters: &Value, offset: i64, limit: i64,
) -> ApiResult<Value> {
    let _lock = state.guard.lock().map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "数据锁不可用".into()))?;
    let c = db(state, pid)?;
    let episode = filters["episode_id"].as_i64();
    let scene = filters["scene_id"].as_i64();
    if let Some(id) = episode {
        let exists = c.query_row("SELECT EXISTS(SELECT 1 FROM episodes WHERE id=?)", [id], |row| row.get::<_, bool>(0))
            .map_err(sql_error)?;
        if !exists { return Err(ApiError(StatusCode::NOT_FOUND, format!("当前项目中不存在 episode_id={id}"))); }
    }
    if let Some(id) = scene {
        let parent = c.query_row("SELECT episode_id FROM scenes WHERE id=?", [id], |row| row.get::<_, i64>(0))
            .optional().map_err(sql_error)?
            .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("当前项目中不存在 scene_id={id}")))?;
        if episode.is_some_and(|id| id != parent) {
            return Err(bad("scene_id 不属于指定的 episode_id；请先用 get_scene 核对场景归属"));
        }
    }

    // Keep list results small and follow the same order used by the reorder operations.
    let (table, episode_column, scene_column, order) = match resource {
        "episodes" => ("episodes", "NULL", "NULL", "r.sort_order, r.id"),
        "scenes" => ("scenes", "r.episode_id", "NULL",
            "COALESCE((SELECT MIN(sort_order) FROM clips WHERE scene_id=r.id),0), r.id"),
        "clips" => ("clips", "r.episode_id", "r.scene_id", "r.sort_order, r.id"),
        _ => return Err(missing()),
    };
    let from = format!("FROM {table} r WHERE (?1 IS NULL OR {episode_column}=?1) AND (?2 IS NULL OR {scene_column}=?2)");
    let total = c.query_row(&format!("SELECT COUNT(*) {from}"), params![episode, scene], |row| row.get::<_, i64>(0))
        .map_err(sql_error)?;
    let mut query = c.prepare(&format!(
        "SELECT r.id, substr(r.title,1,80), {episode_column}, {scene_column} {from} ORDER BY {order} LIMIT ?3 OFFSET ?4"
    )).map_err(sql_error)?;
    let items = query.query_map(params![episode, scene, limit, offset], |row| {
        let mut item = json!({"id":row.get::<_, i64>(0)?, "title":row.get::<_, String>(1)?});
        for (index, key) in [(2, "episode_id"), (3, "scene_id")] {
            if let Some(id) = row.get::<_, Option<i64>>(index)? { item[key] = json!(id); }
        }
        Ok(item)
    }).map_err(sql_error)?.collect::<Result<Vec<_>, _>>().map_err(sql_error)?;
    let end = offset.saturating_add(items.len() as i64);
    Ok(json!({"items":items, "total":total, "next_offset":(end < total).then_some(end)}))
}

pub(super) fn get_clip(c: &Connection, id: i64) -> Result<Value,String> {
    get(c,"clips",id).map_err(|e|e.1)
}
pub(super) fn get_scene(c: &Connection, id: i64) -> Result<Value,String> {
    get(c,"scenes",id).map_err(|e|e.1)
}
fn get(c: &Connection, resource: &str, id: i64) -> ApiResult<Value> {
    enrich(c,resource,rows(c,table(resource)?,Some(id))?.into_iter().next().ok_or_else(missing)?)
}
fn validate(c: &Connection, resource: &str, value: &Value, create: bool) -> ApiResult<()> {
    let fields: &[&str]=match resource {
        "assets"=>&["name","description","enabled","category","design_media_id"],
        "episodes"=>&["title","description","cover_media_id","final_video_media_id","storyboard"],
        "clips"=>&["creation_mode","title","description","prompt","episode_id","scene_id","first_media_id","last_media_id","reference_media_id","generation_options"],
        "prompts"=>&["name","content","category"],
        "screenplays"=>&["title","content","format","episode_id"],
        "media"=>&["name","extension","data_base64","asset_id"],_=>return Err(missing()),
    };
    for (key,item) in value.as_object().ok_or_else(||bad("JSON 必须是对象"))? {
        if ["project_id","id"].contains(&key.as_str()) {continue}
        if resource=="media" && !create && key!="name" {return Err(bad("素材更新仅支持 name"))}
        let scene_placement = create && resource == "clips" && ["anchor_clip_id", "position"].contains(&key.as_str());
        if !scene_placement && !fields.contains(&key.as_str()) {return Err(bad(&format!("不支持的字段：{key}")))}
        if ["name","title","description","content","format","category","extension","data_base64"].contains(&key.as_str()) && !item.is_string(){return Err(bad(&format!("{key} 必须是字符串")))}
        if ["name","title"].contains(&key.as_str()) && item.as_str().unwrap_or("").trim().is_empty(){return Err(bad("名称不能为空"))}
        if key=="enabled" && !item.is_boolean(){return Err(bad("enabled 必须是布尔值"))}
        if resource=="assets" && key=="category" && !["person","location","object","creature","vehicle","other"].contains(&item.as_str().unwrap_or("")) {
            return Err(bad("资产类别必须为 person/location/object/creature/vehicle/other"));
        }
        if key.ends_with("_media_id") && !item.is_null() {
            let mid=item.as_i64().filter(|n|*n>0).ok_or_else(||bad("素材 ID 无效"))?;
            let m=media(c,Some(mid)).ok_or_else(||bad("引用的素材不存在或已删除"))?;
            if key == "final_video_media_id" {
                if m["kind"] != "video" {return Err(bad("成片必须是视频素材"))}
            } else if m["kind"]!="image" {return Err(bad("该字段必须引用图片素材"))}
        }
        if ["asset_id","episode_id","scene_id"].contains(&key.as_str()) && !item.as_i64().is_some_and(|n|n>0) {return Err(bad(&format!("{key} 必须是正整数")))}
        if key=="creation_mode" && !["default","canvas"].contains(&item.as_str().unwrap_or("")){return Err(bad("创建方式必须为 default 或 canvas"))}
        if key=="creation_mode" && !create && get(c,"clips",value["id"].as_i64().unwrap_or(0))?["creation_mode"]!=*item{return Err(bad("片段创建方式不可更改"))}
        if key=="format" && !["markdown","csv"].contains(&item.as_str().unwrap_or("")) {return Err(bad("剧本格式必须为 markdown 或 csv"))}
        if key=="generation_options" && !item.is_object(){return Err(bad("generation_options 必须是对象"))}
    }
    if create {
        let name=if resource=="clips" || resource=="episodes" || resource=="screenplays" {"title"} else {"name"};
        if value[name].as_str().unwrap_or("").trim().is_empty(){return Err(bad(&format!("缺少 {name}")))}
    }
    if ["clips","screenplays"].contains(&resource) && (create || value.get("episode_id").is_some()) {
        let id=value["episode_id"].as_i64().ok_or_else(||bad("缺少有效的 episode_id"))?;
        get(c,"episodes",id)?;
    }
    if resource=="screenplays" {
        let current = if create { json!({}) } else { get(c,"screenplays",intv(value,"id")?)? };
        let episode_id = value["episode_id"].as_i64().or(current["episode_id"].as_i64()).ok_or_else(||bad("缺少有效的 episode_id"))?;
        let format = value["format"].as_str().or(current["format"].as_str()).unwrap_or("markdown");
        let duplicate: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM screenplays WHERE episode_id=? AND format=? AND id!=?)",params![episode_id,format,value["id"].as_i64().unwrap_or(0)],|r|r.get(0)).map_err(sql_error)?;
        if duplicate { return Err(ApiError(StatusCode::CONFLICT,"本集已有同类型剧本，请直接编辑已有内容".into())); }
    }
    Ok(())
}

fn batch_ids(value: &Value) -> ApiResult<Vec<i64>> {
    let items = value["ids"].as_array()
        .filter(|ids| (1..=100).contains(&ids.len()))
        .ok_or_else(|| bad("ids 必须包含 1 到 100 个资源 ID"))?;
    let mut seen = std::collections::HashSet::new();
    let mut ids = Vec::with_capacity(items.len());
    for item in items {
        let id = item.as_i64().filter(|id| *id > 0)
            .ok_or_else(|| bad("资源 ID 必须是正整数"))?;
        if !seen.insert(id) {
            return Err(bad("资源 ID 不能重复"));
        }
        ids.push(id);
    }
    Ok(ids)
}

fn batch_delete(c: &mut Connection, resource: &str, value: &Value) -> ApiResult<Value> {
    let table = match resource {
        "asset-relations" => "asset_relations",
        _ => table(resource)?,
    };
    let ids = batch_ids(value)?;
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(sql_error)?;
    let delete_sql = format!("DELETE FROM {table} WHERE id=?");
    for &id in &ids {
        if resource == "media" {
            catalog::trash(&tx, id)?;
        } else if tx.execute(&delete_sql, [id]).map_err(sql_error)? == 0 {
            return Err(ApiError(StatusCode::NOT_FOUND, format!("资源 {id} 不存在")));
        }
    }
    tx.commit().map_err(sql_error)?;
    Ok(json!({"deleted":true,"ids":ids,"count":ids.len()}))
}

fn apply_patch(c: &Connection, resource: &str, id: i64, mut value: Value) -> ApiResult<()> {
    if resource == "asset-relations" {
        return asset_relations::update(c, id, &value);
    }
    value["id"] = json!(id);
    if resource == "scenes" {
        scenes::update_fields(c, &value)?;
        return Ok(());
    }

    let mut merged = get(c, resource, id)?;
    validate(c, resource, &value, false)?;
    if resource == "clips" && ["episode_id", "scene_id"].iter().any(|key|
        value.get(*key).is_some_and(|v| v != &merged[*key])
    ) {
        return Err(bad("片段不能直接更改所属剧集或场景，请在场景中调整成员"));
    }
    for (key, item) in value.as_object().unwrap() {
        merged[key] = item.clone();
    }
    match resource {
        "screenplays" => screenplays::update(c, &merged)?,
        "assets" => update_role_fields(c, &merged)?,
        "episodes" => update_episode_fields(c, &merged)?,
        "clips" => update_clip_fields(c, &merged)?,
        "prompts" => update_prompt_fields(c, &merged)?,
        "media" => rename_media(c, &merged)?,
        _ => return Err(missing()),
    }
    Ok(())
}

fn batch_update(c: &mut Connection, resource: &str, value: &Value) -> ApiResult<Value> {
    if value.as_object().is_some_and(|fields| fields.keys().any(|key| key != "updates")) {
        return Err(bad("批量更新请求仅支持 updates 字段"));
    }
    let updates = value["updates"].as_array()
        .filter(|items| (1..=100).contains(&items.len()))
        .ok_or_else(|| bad("updates 必须包含 1 到 100 条更新"))?;
    let mut seen = std::collections::HashSet::new();
    let mut ids = Vec::with_capacity(updates.len());
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(sql_error)?;
    for item in updates {
        let item = item.as_object().filter(|item| item.len() == 2)
            .ok_or_else(|| bad("每条更新仅支持 id 和 data"))?;
        let id = item.get("id").and_then(Value::as_i64).filter(|id| *id > 0)
            .ok_or_else(|| bad("资源 ID 必须是正整数"))?;
        if !seen.insert(id) {
            return Err(bad("资源 ID 不能重复"));
        }
        let fields = item.get("data").and_then(Value::as_object).filter(|fields| !fields.is_empty())
            .ok_or_else(|| bad("每条更新都必须包含非空的 data 对象"))?;
        if fields.contains_key("id") || fields.contains_key("project_id") {
            return Err(bad("data 不能指定资源 ID 或项目 ID"));
        }
        apply_patch(&tx, resource, id, item["data"].clone())
            .map_err(|ApiError(status, message)| ApiError(status, format!("资源 {id}：{message}")))?;
        ids.push(id);
    }
    if resource == "scenes" {
        // Regrouping can remove a scene emptied by a later update in the same batch.
        for &id in &ids {
            if rows(&tx, "scenes", Some(id))?.is_empty() {
                return Err(ApiError(StatusCode::CONFLICT, format!("重新分组会移除待更新的场景 {id}")));
            }
        }
    }
    tx.commit().map_err(sql_error)?;
    Ok(json!({"updated":true,"ids":ids,"count":ids.len()}))
}

// All CRUD operations share the same lock as the existing generation and storage services.
pub(crate) fn crud(state: &AppState, method: &str, path: &str, mut value: Value) -> ApiResult<Value> {
    let parts:Vec<_>=path.trim_matches('/').split('/').collect();
    let _lock=state.guard.lock().map_err(|_|ApiError(StatusCode::INTERNAL_SERVER_ERROR,"数据锁不可用".into()))?;
    if parts.first()==Some(&"projects") && parts.len()<=2 {
        let id=parts.get(1).copied();
        if id.is_none() {
            return match method {
                "GET"=>Ok(json!(registry(state)?)),
                "POST"=>{if value["name"].as_str().unwrap_or("").trim().is_empty(){return Err(bad("项目名称不能为空"))}Ok(create_project(state,&value)?)},
                _=>Err(ApiError(StatusCode::METHOD_NOT_ALLOWED,"集合支持 GET/POST".into())),
            };
        }
        let id=id.unwrap();
        if method=="DELETE" { return project_deletion::remove(state, id, &value); }
        project(state,id)?;
        match method {
            "GET"=>Ok(snapshot(state,id)?["project"].clone()),
            "PATCH"=>{
                let fields=value.as_object().ok_or_else(||bad("JSON 必须是对象"))?;
                for key in fields.keys() {if !["name","outline","agents_md","documents","timelines"].contains(&key.as_str()){return Err(bad("不支持的项目字段"))}}
                if let Some(name)=value.get("name") {if name.as_str().map_or(true,|s|s.trim().is_empty()){return Err(bad("项目名称不能为空"))}}
                if value.get("outline").is_some_and(|v|!v.is_string()){return Err(bad("大纲必须是文本"))}
                if value.get("agents_md").is_some_and(|v|!v.is_string()){return Err(bad("AGENTS.md 必须是文本"))}
                if let Some(docs)=value.get("documents") {
                    let docs=docs.as_array().ok_or_else(||bad("文档必须是数组"))?;
                    let mut ids=std::collections::HashSet::new();
                    for doc in docs {
                        let id=doc["id"].as_str().filter(|s|!s.trim().is_empty()).ok_or_else(||bad("文档 ID 无效"))?;
                        if !ids.insert(id) || doc["title"].as_str().map_or(true,|s|s.trim().is_empty()) || !doc["content"].is_string(){return Err(bad("文档需要唯一 ID、标题和正文"))}
                    }
                }
                if let Some(timelines)=value.get("timelines") {validate_timelines(timelines)?;}
                let c=db(state,id)?;
                let raw:Option<String>=c.query_row("SELECT value FROM settings WHERE key='project_config'",[],|r|r.get(0)).optional().map_err(sql_error)?;
                let mut config:Value=raw.and_then(|s|serde_json::from_str(&s).ok()).unwrap_or(json!({"outline":"","documents":[],"timelines":[]}));
                for key in ["outline","agents_md","documents","timelines"] {if let Some(v)=value.get(key){config[key]=v.clone();}}
                c.execute("INSERT INTO settings(key,value) VALUES('project_config',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[config.to_string()]).map_err(sql_error)?;
                let mut all=registry(state)?;let p=all.iter_mut().find(|p|p["id"]==id).ok_or_else(missing)?;
                if let Some(name)=value["name"].as_str(){p["name"]=json!(name.trim());}
                p["updated_at"]=json!("刚刚");let mut result=p.clone();save_registry(state,&all)?;
                result["agents_md"]=config.get("agents_md").cloned().unwrap_or(json!(""));result["outline"]=config["outline"].clone();result["documents"]=config["documents"].clone();result["timelines"]=config.get("timelines").cloned().unwrap_or(json!([]));Ok(result)
            },
            _=>Err(ApiError(StatusCode::METHOD_NOT_ALLOWED,"不支持的方法".into())),
        }
    } else {
        let (pid,resource,id)=if parts.first()==Some(&"projects") && parts.len()==5 && parts[2]=="episodes" && ["scenes","clips","screenplays"].contains(&parts[4]) {
            let episode_id=parts[3].parse::<i64>().ok().filter(|n|*n>0).ok_or_else(||bad("剧集 ID 无效"))?;
            if value.get("episode_id").is_some_and(|v|v.as_i64()!=Some(episode_id)) {return Err(bad("episode_id 与路径不一致"))}
            value["episode_id"]=json!(episode_id);
            (parts[1].to_string(),parts[4],None)
        } else if parts.first()==Some(&"projects") && (3..=4).contains(&parts.len()) {
            (parts[1].to_string(),parts[2],parts.get(3).copied())
        } else if parts.len()<=2 {
            (strv(&value,"project_id")?,parts[0],parts.get(1).copied())
        } else {return Err(missing())};
        if !["asset-relations","asset-graph"].contains(&resource) { table(resource)?; }
        if method == "DELETE" && parts.len() == 3 && parts[0] == "projects"
            && ["assets", "asset-relations", "media", "episodes", "scenes", "clips", "prompts"].contains(&resource)
        {
            let result = batch_delete(&mut db(state, &pid)?, resource, &value)?;
            touch(state, &pid);
            return Ok(result);
        }
        if method == "PATCH" && parts.len() == 3 && parts[0] == "projects" && resource != "asset-graph" {
            let result = batch_update(&mut db(state, &pid)?, resource, &value)?;
            touch(state, &pid);
            return Ok(result);
        }
        value["project_id"]=json!(pid);
        let mut c=db(state,&pid)?;
        let id=id.map(|id|id.parse::<i64>().ok().filter(|n|*n>0).ok_or_else(||bad("资源 ID 无效"))).transpose()?;
        if ["asset-relations","asset-graph"].contains(&resource) {
            return asset_relations::handle(state,&c,&pid,method,resource,id,&value);
        }
        let table=table(resource)?;
        if let Some(id)=id {
            value["id"]=json!(id);
            match method {
                "GET"=>get(&c,resource,id),
                "PATCH"=>{
                    let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(sql_error)?;
                    apply_patch(&tx,resource,id,value)?;
                    let result=get(&tx,resource,id)?;
                    tx.commit().map_err(sql_error)?;
                    if resource!="media" {touch(state,&pid);}
                    Ok(result)
                },
                "DELETE"=>{
                    get(&c,resource,id)?;
                    if resource=="media" {manage_media(state,&value,true)?;} else {
                        c.execute(&format!("DELETE FROM {table} WHERE id=?"),[id]).map_err(sql_error)?;
                    }
                    touch(state,&pid);Ok(json!({"deleted":true}))
                },
                _=>Err(ApiError(StatusCode::METHOD_NOT_ALLOWED,"资源支持 GET/PATCH/DELETE".into())),
            }
        } else {
            match method {
                "GET"=>{
                    if resource=="media" {return Ok(catalog::list(&c,&value)?)}
                    if let Some(ep)=value.get("episode_id") { if ["scenes","clips","screenplays"].contains(&resource) { get(&c,"episodes",ep.as_i64().ok_or_else(||bad("剧集 ID 无效"))?)?; } }
                    let mut all=rows(&c,table,None)?;
                    if resource=="assets" {
                        if let Some(category)=value.get("category") {
                            if !["person","location","object","creature","vehicle","other"].contains(&category.as_str().unwrap_or("")) {return Err(bad("资产类别无效"));}
                            all.retain(|role|role["category"]==*category);
                        }
                        if let Some(enabled)=value.get("enabled") {
                            let enabled=enabled.as_bool().ok_or_else(||bad("enabled 必须是布尔值"))?;
                            all.retain(|role|role["enabled"].as_i64().map(|n|n!=0)==Some(enabled));
                        }
                        if let Some(query)=value.get("query") {
                            let query=query.as_str().ok_or_else(||bad("query 必须是字符串"))?.trim().to_lowercase();
                            all.retain(|role|["name","description"].iter().any(|key|role[key].as_str().unwrap_or("").to_lowercase().contains(&query)));
                        }
                    }
                    if ["scenes","clips","screenplays"].contains(&resource) {if let Some(ep)=value.get("episode_id") {all.retain(|s|s["episode_id"]==*ep);}}
                    if resource=="clips" {
                        if let Some(scene)=value.get("scene_id") {
                            let id=scene.as_i64().ok_or_else(||bad("场景 ID 无效"))?;
                            if !c.query_row("SELECT EXISTS(SELECT 1 FROM scenes WHERE id=?)",[id],|row|row.get::<_,bool>(0)).map_err(sql_error)? { return Err(missing()); }
                            all.retain(|clip|clip["scene_id"]==id);
                        }
                    }
                    let mut all=all.into_iter().map(|v|enrich(&c,resource,v)).collect::<ApiResult<Vec<_>>>()?;
                    if ["episodes","scenes","clips"].contains(&resource) {all.sort_by_key(|s|s["sort_order"].as_i64().unwrap_or(0));}
                    Ok(json!(all))
                },
                "POST"=>{
                    if resource=="scenes" { return Ok(scenes::create(state,&value)?); }
                    validate(&c,resource,&value,true)?;
                    let item=match resource {"screenplays"=>screenplays::insert(state,&value)?,"assets"=>insert_role(state,&value)?,"episodes"=>insert_episode(state,&value)?,"clips"=>insert_clip(state,&value)?,"prompts"=>insert_prompt(state,&value)?,"media"=>{
                        let bytes=base64::engine::general_purpose::STANDARD.decode(strv(&value,"data_base64")?).map_err(|_|bad("Base64 数据无效"))?;
                        if bytes.len()>100*1024*1024{return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE,"素材不能超过 100 MB".into()))}
                        let ext=strv(&value,"extension")?;
                        let temp=state.root.join(format!(".upload-{}.{}",Uuid::new_v4(),safe_extension(&ext)?));
                        fs::write(&temp,bytes).map_err(|e|ApiError(StatusCode::INTERNAL_SERVER_ERROR,e.to_string()))?;
                        let result=import_uploaded(state,&pid,&temp,&strv(&value,"name")?,opti(&value,"asset_id"));let _=fs::remove_file(&temp);result?
                    },_=>unreachable!()};
                    let id=item["id"].as_i64().unwrap();
                    // Apply optional create-time references using the same validation as PATCH.
                    let mut merged=get(&c,resource,id)?;
                    for (key,item) in value.as_object().unwrap(){merged[key]=item.clone();}
                    match resource {"assets"=>{update_role(state,&merged)?;},"episodes"=>{update_episode(state,&merged)?;} ,_=>{}}
                    get(&c,resource,id)
                },
                _=>Err(ApiError(StatusCode::METHOD_NOT_ALLOWED,"集合支持 GET/POST".into())),
            }
        }
    }
}
pub(crate) fn safe_extension(ext: &str)->ApiResult<String>{
    let ext=ext.trim_start_matches('.').to_ascii_lowercase();
    if !["png","jpg","jpeg","webp","gif","svg","mp4","mov","webm","mkv","mp3","wav","m4a","aac","ogg","flac"].contains(&ext.as_str()){return Err(bad("不支持的素材格式"))}Ok(ext)
}
pub(crate) fn import_uploaded(state:&AppState,pid:&str,path:&Path,name:&str,role:Option<i64>)->ApiResult<Value>{
    if name.trim().is_empty(){return Err(bad("素材名称不能为空"))}
    let c=db(state,pid)?;
    if let Some(role)=role {get(&c,"assets",role)?;}
    let item=import_media_with_name(state,&json!({"project_id":pid,"source_path":path,"asset_id":role}),Some(name))?;
    get(&c,"media",item["id"].as_i64().unwrap())
}

pub(crate) fn action(state:&AppState,path:&str,value:Value)->ApiResult<Value>{
    if path == "/media/delete-impact" {
        let ids = batch_ids(&value)?;
        return Ok(catalog::delete_impact(&db(state, &project_id(&value)?)?, &ids)?);
    }
    if path == "/media/batch-delete" {
        let pid = project_id(&value)?;
        let ids = batch_ids(&value)?;
        let permanent = value["permanent"].as_bool().ok_or_else(|| bad("permanent 必须是布尔值"))?;
        let reviewed = match value.get("detach_references") {
            None | Some(Value::Bool(false)) => None,
            Some(Value::Bool(true)) => Some(value["expected_usages"].as_object().filter(|reviewed|
                reviewed.len() == ids.len() && ids.iter().all(|id| reviewed.get(&id.to_string()).is_some_and(Value::is_array)))
                .ok_or_else(|| bad("请先核对每项素材的用途"))?),
            _ => return Err(bad("detach_references 必须是布尔值")),
        };
        let _lock = state.guard.lock().map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "数据锁不可用".into()))?;
        let root = PathBuf::from(strv(&project(state, &pid)?, "path")?);
        let result = catalog::batch_delete(&mut db(state, &pid)?, &root, &ids, permanent, reviewed);
        if result["items"].as_array().is_some_and(|items| items.iter().any(|item| item["status"] == "deleted")) {
            touch(state, &pid);
        }
        return Ok(result);
    }
    if let Some(action)=path.strip_prefix("/skills/") {
        return Ok(skills::command(state, action, &value)?);
    }
    if ["/agent/config", "/agent/config/save", "/agent/reasoning", "/agent/sessions", "/agent/create", "/agent/session", "/agent/run", "/agent/cancel", "/agent/delete", "/agent/respond"].contains(&path) {
        return Ok(agent::command(state, path, &value)?);
    }
    if let Some(resource)=["scenes","clips"].into_iter().find(|resource| path==format!("/{resource}") || path==format!("/{resource}/update") || path==format!("/{resource}/delete")) {
        if path.ends_with("/update") || path.ends_with("/delete") {
            let id=intv(&value,"id")?;
            let method=if path.ends_with("/update") {"PATCH"} else {"DELETE"};
            return crud(state,method,&format!("{resource}/{id}"),value);
        }
        return crud(state,"POST",resource,value);
    }
    const ALLOWED:&[&str]=&["/canvas/load","/canvas/save","/editor/projects","/editor/save","/editor/delete","/editor/probe","/editor/export","/app/settings/load","/app/settings/save","/project","/project/changes","/projects/open","/projects/migrate","/projects/backup","/projects/restore","/media/import","/media/export","/media/pose-reference","/media/thumbnail","/media/create-svg","/media/usage","/media/restore","/media/purge","/media/video-frame","/media/trim-video","/media/extract-audio","/media/trim-audio","/media/audio-waveform","/storage/scan","/storage/cleanup","/assets/media/add","/assets/media/rename","/assets/media/delete","/assets/audio/save","/assets/audio/delete","/scripts/load","/scripts/save","/scripts/publish","/tasks","/tasks/resume-video","/generations/image","/generations/video","/generations/clip-preview","/generations/scene-preview","/generations/scene-video","/generations/tts","/generations/asr","/speech/transcribe","/speech/synthesize","/prompts/optimize","/storyboard/generate","/storyboard/plan","/storyboard/validate","/clips/reorder","/clips/duplicate","/clips/select-video","/clips/delete-video","/scenes/reorder","/scenes/duplicate","/scenes/ungroup","/scenes/merge","/scenes/select-video","/scenes/delete-video","/episodes/reorder","/episodes/merge","/settings"];
    if !ALLOWED.contains(&path){return Err(missing())}
    Ok(dispatch(state,"POST".into(),path.into(),Some(value))?)
}

#[cfg(test)]
mod project_config_tests {
    use super::*;
    fn timeline_fixture() -> (AppState, String, String) {
        let root=Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("tmp-codex-diagnostics").join(format!("project-timelines-{}",Uuid::new_v4()));
        storage::initialize_root(&root).unwrap();
        let state=AppState{root,guard:std::sync::Arc::new(Mutex::new(()))};
        let created=crud(&state,"POST","projects",json!({"name":"Original"})).unwrap();
        let pid=created["id"].as_str().unwrap().to_string();
        let path=format!("projects/{pid}");
        (state,pid,path)
    }
    #[test]
    fn scene_actions_insert_beside_middle_scene() {
        let (state, pid, path) = timeline_fixture();
        let episode = crud(&state, "POST", &format!("{path}/episodes"), json!({"title":"Episode"})).unwrap();
        let scenes = format!("{path}/episodes/{}/clips", episode["id"]);
        let create = |body| crud(&state, "POST", &scenes, body).unwrap()["id"].clone();
        let first = create(json!({"title":"First"}));
        let middle = create(json!({"title":"Middle"}));
        let last = create(json!({"title":"Last"}));
        let before = create(json!({"title":"Before","anchor_clip_id":middle,"position":"before"}));
        let after = create(json!({"title":"After","anchor_clip_id":middle,"position":"after"}));
        let copy = |position| action(&state, "/clips/duplicate", json!({"project_id":pid,"id":middle,"position":position})).unwrap()["id"].clone();
        let copy_before = copy("before");
        let copy_after = copy("after");
        let list = crud(&state, "GET", &scenes, json!({})).unwrap();
        let ids: Vec<_> = list.as_array().unwrap().iter().map(|scene| scene["id"].clone()).collect();
        assert_eq!(ids, vec![first,before,copy_before,middle,copy_after,after,last]);
        fs::remove_dir_all(&state.root).unwrap();
    }
    #[test]
    fn batch_delete_rolls_back_when_an_id_is_missing() {
        let (state, _, path) = timeline_fixture();
        let path = format!("{path}/prompts");
        let first = crud(&state, "POST", &path, json!({"name":"First"})).unwrap();
        let second = crud(&state, "POST", &path, json!({"name":"Second"})).unwrap();
        let error = crud(&state, "DELETE", &path, json!({"ids":[first["id"], i64::MAX]}))
            .unwrap_err();
        assert_eq!(error.0, StatusCode::NOT_FOUND);
        assert_eq!(crud(&state, "GET", &path, json!({})).unwrap().as_array().unwrap().len(), 2);
        let ids = json!([first["id"], second["id"]]);
        assert_eq!(
            crud(&state, "DELETE", &path, json!({"ids":ids})).unwrap(),
            json!({"deleted":true,"ids":ids,"count":2})
        );
        assert_eq!(crud(&state, "GET", &path, json!({})).unwrap(), json!([]));
        fs::remove_dir_all(state.root).unwrap();
    }

    #[test]
    fn media_batch_trash_processes_each_item_and_retries_safely() {
        let (state, pid, path) = timeline_fixture();
        let c = db(&state, &pid).unwrap();
        c.execute_batch("INSERT INTO media(id,name,path,kind,created_at) VALUES
            (1,'first','/fixture/first.png','image','1'),
            (2,'used','/fixture/used.png','image','1'),
            (3,'last','/fixture/last.png','image','1');
            INSERT INTO assets(name,design_media_id,created_at) VALUES('Uses image',2,'1');").unwrap();
        let media_path = format!("{path}/media");
        let ids = json!([1, 2, 999, 3]);
        let batch = |ids: &Value| action(&state, "/media/batch-delete", json!({"project_id":pid,"ids":ids,"permanent":false}));
        assert_eq!(batch(&json!([1, 1])).unwrap_err().0, StatusCode::BAD_REQUEST);
        assert_eq!(crud(&state, "DELETE", &media_path, json!({"ids":[1, 2]})).unwrap_err().0, StatusCode::CONFLICT);
        assert_eq!(crud(&state, "GET", &media_path, json!({"usage":"trash"})).unwrap()["total"], 0);

        c.execute("INSERT INTO background_jobs(operation,status,prompt,created_at,updated_at) VALUES('image','running','','1','1')", []).unwrap();
        assert_eq!(batch(&json!([1])).unwrap()["items"][0]["status"], "failed");
        c.execute("UPDATE background_jobs SET status='completed'", []).unwrap();
        assert_eq!(batch(&ids).unwrap()["items"], json!([
            {"id":1,"status":"deleted"},
            {"id":2,"status":"skipped","error":"素材仍被使用，请在用途明细中查看并解除引用"},
            {"id":999,"status":"skipped","error":"素材已不存在"},
            {"id":3,"status":"deleted"}
        ]));
        let before_retry = catalog::revisions(&c).unwrap();
        let retry = batch(&ids).unwrap();
        assert_eq!(retry["items"][0], json!({"id":1,"status":"skipped","error":"素材已在回收站"}));
        assert_eq!(retry["items"][3], json!({"id":3,"status":"skipped","error":"素材已在回收站"}));
        assert_eq!(catalog::revisions(&c).unwrap(), before_retry);
        assert_eq!(crud(&state, "GET", &media_path, json!({"usage":"trash"})).unwrap()["total"], 2);
        drop(c);
        fs::remove_dir_all(state.root).unwrap();
    }

    #[test]
    fn media_batch_purge_preserves_shared_and_restored_files() {
        let (state, pid, _) = timeline_fixture();
        let root = PathBuf::from(strv(&project(&state, &pid).unwrap(), "path").unwrap());
        let shared = root.join("assets/shared.png");
        let restored = root.join("assets/restored.png");
        let external = root.join("outside.png");
        for path in [&shared, &restored, &external] { fs::write(path, b"fixture").unwrap(); }
        let c = db(&state, &pid).unwrap();
        for (id, path) in [(1, &shared), (2, &shared), (3, &restored), (4, &external)] {
            c.execute("INSERT INTO media(id,name,path,kind,created_at,deleted_at) VALUES (?,'fixture',?,'image','1','1')",
                params![id, path.to_str().unwrap()]).unwrap();
        }
        action(&state, "/media/restore", json!({"project_id":pid,"id":3})).unwrap();
        let purge = |ids: Value| action(&state, "/media/batch-delete", json!({"project_id":pid,"ids":ids,"permanent":true})).unwrap();
        let result = purge(json!([1, 3, 4]));
        assert_eq!(result["items"], json!([
            {"id":1,"status":"deleted"},
            {"id":3,"status":"skipped","error":"素材当前不在回收站"},
            {"id":4,"status":"failed","error":"仅允许操作本项目 assets 目录中的普通文件"}
        ]));
        assert!(shared.is_file() && restored.is_file() && external.is_file());
        assert_eq!(purge(json!([1, 2]))["items"], json!([
            {"id":1,"status":"skipped","error":"素材已永久删除"},
            {"id":2,"status":"deleted"}
        ]));
        assert!(!shared.exists());
        assert!(restored.is_file() && external.is_file());
        assert!(action(&state, "/media/restore", json!({"project_id":pid,"id":1})).is_err());
        drop(c);
        fs::remove_dir_all(state.root).unwrap();
    }

    #[test]
    fn media_force_delete_requires_current_review_and_detaches_existing_uses() {
        let (state, pid, _) = timeline_fixture();
        let root = PathBuf::from(strv(&project(&state, &pid).unwrap(), "path").unwrap());
        let referenced = root.join("assets/used.png");
        fs::write(&referenced, b"fixture").unwrap();
        let c = db(&state, &pid).unwrap();
        c.execute("INSERT INTO media(id,name,path,kind,created_at) VALUES(1,'used',?,'image','1')",
            [referenced.to_str().unwrap()]).unwrap();
        c.execute_batch("INSERT INTO media(id,name,path,kind,created_at) VALUES(2,'unused','/fixture/unused.png','image','1');
            INSERT INTO assets(id,name,design_media_id,created_at) VALUES(1,'角色',1,'1');").unwrap();
        let review = |ids: Value| action(&state, "/media/delete-impact", json!({"project_id":pid,"ids":ids})).unwrap();
        let remove = |ids: Value, expected: Value| action(&state, "/media/batch-delete", json!({
            "project_id":pid,"ids":ids,"permanent":false,"detach_references":true,"expected_usages":expected
        }));
        let old_uses = review(json!([1, 2]));
        assert_eq!(old_uses["items"][0]["uses"][0]["purpose"], "资产主图");
        assert_eq!(remove(json!([1, 2]), json!({"1":old_uses["items"][0]["uses"]})).unwrap_err().0, StatusCode::BAD_REQUEST);

        c.execute_batch("INSERT INTO episodes(id,title,sort_order,created_at,cover_media_id) VALUES(1,'剧集',0,'1',1);").unwrap();
        let result = remove(json!([1, 2]), json!({"1":old_uses["items"][0]["uses"],"2":[]})).unwrap();
        assert_eq!(result["items"], json!([
            {"id":1,"status":"failed","error":"素材用途已变化，请核对最新用途后重试"},
            {"id":2,"status":"deleted"}
        ]));
        assert_eq!(c.query_row("SELECT cover_media_id FROM episodes WHERE id=1", [], |r| r.get::<_,i64>(0)).unwrap(), 1);

        let uses = review(json!([1]));
        assert_eq!(uses["items"][0]["uses"].as_array().unwrap().len(), 2);
        c.execute_batch("UPDATE assets SET design_media_id=NULL WHERE id=1;
            DELETE FROM asset_media WHERE asset_id=1 AND media_id=1;").unwrap();
        assert_eq!(remove(json!([1]), json!({"1":uses["items"][0]["uses"]})).unwrap()["items"],
            json!([{"id":1,"status":"deleted"}]));
        assert_eq!(c.query_row("SELECT cover_media_id FROM episodes WHERE id=1", [], |r| r.get::<_,Option<i64>>(0)).unwrap(), None);
        assert_eq!(review(json!([1]))["items"][0]["uses"], json!([]));
        assert!(referenced.is_file());
        action(&state, "/media/restore", json!({"project_id":pid,"id":1})).unwrap();
        assert_eq!(review(json!([1]))["items"][0]["uses"], json!([]));
        drop(c);
        fs::remove_dir_all(state.root).unwrap();
    }

    #[test]
    fn media_force_purge_rolls_back_detachment_if_file_is_outside_assets() {
        let (state, pid, _) = timeline_fixture();
        let root = PathBuf::from(strv(&project(&state, &pid).unwrap(), "path").unwrap());
        let file = root.join("outside.png");
        fs::write(&file, b"fixture").unwrap();
        let c = db(&state, &pid).unwrap();
        c.execute("INSERT INTO media(id,name,path,kind,created_at) VALUES(1,'outside',?,'image','1')", [file.to_str().unwrap()]).unwrap();
        c.execute_batch("INSERT INTO assets(id,name,design_media_id,created_at) VALUES(1,'角色',1,'1');
            UPDATE media SET deleted_at='1' WHERE id=1;").unwrap();
        let uses = action(&state, "/media/delete-impact", json!({"project_id":pid,"ids":[1]})).unwrap();
        let request = json!({"project_id":pid,"ids":[1],"permanent":true,"detach_references":true,"expected_usages":{"1":uses["items"][0]["uses"]}});
        assert_eq!(action(&state, "/media/batch-delete", request).unwrap()["items"], json!([
            {"id":1,"status":"failed","error":"仅允许操作本项目 assets 目录中的普通文件"}
        ]));
        assert_eq!(c.query_row("SELECT design_media_id FROM assets WHERE id=1", [], |r| r.get::<_,i64>(0)).unwrap(), 1);
        assert!(file.is_file());
        drop(c);
        fs::remove_dir_all(state.root).unwrap();
    }

    #[test]
    fn batch_update_rolls_back_if_regrouping_removes_a_target_scene() {
        let (state, _, path) = timeline_fixture();
        let episode = crud(&state, "POST", &format!("{path}/episodes"), json!({"title":"Episode"})).unwrap();
        let scenes = format!("{path}/scenes");
        let create = |title| crud(&state, "POST", &scenes, json!({"title":title,"episode_id":episode["id"]})).unwrap();
        let first = create("First");
        let second = create("Second");
        let error = crud(&state, "PATCH", &scenes, json!({"updates":[
            {"id":first["id"],"data":{"title":"Changed"}},
            {"id":second["id"],"data":{"clip_ids":[first["clips"][0]["id"],second["clips"][0]["id"]]}}
        ]})).unwrap_err();
        assert_eq!(error.0, StatusCode::CONFLICT);
        assert_eq!(crud(&state, "GET", &scenes, json!({})).unwrap(), json!([first,second]));
        fs::remove_dir_all(state.root).unwrap();
    }

    fn sample_timelines() -> Value {
        json!([
            {"id":"main","title":"主线","description":"按叙事顺序排列","entries":[
                {"id":"future","time":"2035 年","events":[{"id":"reunion","content":"众人重逢"}]},
                {"id":"school","time":"高三开学","events":[{"id":"return","content":"主角回到高中"},{"id":"meet","content":"同一时刻，好友来到教室\n两人重逢"}]},
                {"id":"another-perspective","time":"高三开学","events":[{"id":"plan","content":"另一视角中的计划"}]}
            ]},
            {"id":"backstory","title":"人物前史","description":"","entries":[]}
        ])
    }
    #[test]
    fn timelines_preserve_order_and_survive_reload_and_backup() {
        let (state,pid,path)=timeline_fixture();
        assert_eq!(snapshot(&state,&pid).unwrap()["project"]["timelines"],json!([]));
        // Existing project databases do not have a timelines key.
        let documents=json!([{"id":"notes","title":"笔记","content":"保留原文"}]);
        let legacy=json!({"outline":"旧大纲","agents_md":"工作规范","documents":documents});
        db(&state,&pid).unwrap().execute("INSERT INTO settings(key,value) VALUES('project_config',?)",[legacy.to_string()]).unwrap();
        assert_eq!(crud(&state,"GET",&path,json!({})).unwrap()["timelines"],json!([]));
        assert_eq!(crud(&state,"PATCH",&path,json!({"name":"Renamed"})).unwrap()["timelines"],json!([]));
        let timelines=sample_timelines();
        let result=crud(&state,"PATCH",&path,json!({"timelines":timelines})).unwrap();
        assert_eq!(result["timelines"],timelines);
        assert_eq!(result["outline"],legacy["outline"]);
        assert_eq!(result["agents_md"],legacy["agents_md"]);
        assert_eq!(result["documents"],documents);
        let reopened=AppState{root:state.root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
        assert_eq!(crud(&reopened,"GET",&path,json!({})).unwrap()["timelines"],timelines);
        let updated=crud(&reopened,"PATCH",&path,json!({"outline":"新大纲","documents":[]})).unwrap();
        assert_eq!(updated["timelines"],timelines);
        assert_eq!(snapshot(&reopened,&pid).unwrap()["project"]["timelines"],timelines);
        let backup=state.root.join("timelines.spielberg-backup");
        project_backup::command(&reopened,&json!({"project_id":pid,"path":backup}),false).unwrap();
        let restored=project_backup::command(&reopened,&json!({"path":backup}),true).unwrap();
        let restored_pid=restored["id"].as_str().unwrap();
        assert_eq!(snapshot(&reopened,restored_pid).unwrap()["project"]["timelines"],timelines);
        assert_eq!(crud(&reopened,"PATCH",&path,json!({"timelines":[]})).unwrap()["timelines"],json!([]));
        assert_eq!(snapshot(&reopened,&pid).unwrap()["project"]["timelines"],json!([]));
        assert_eq!(snapshot(&reopened,restored_pid).unwrap()["project"]["timelines"],timelines);
        fs::remove_dir_all(state.root).unwrap();
    }
    #[test]
    fn invalid_timelines_are_rejected_without_changing_saved_configuration() {
        let (state,pid,path)=timeline_fixture();
        let timelines=sample_timelines();
        crud(&state,"PATCH",&path,json!({"timelines":timelines,"outline":"保留大纲"})).unwrap();
        let mut invalid=vec![Value::Null,json!({}),json!([null])];
        for (pointer,bad_value) in [
            ("/0/id",json!(" ")),("/0/id",json!(2)),
            ("/0/title",json!("\n")),("/0/title",Value::Null),
            ("/0/description",json!(3)),("/0/entries",json!({})),
            ("/0/entries/0/id",json!("")),("/0/entries/0/time",json!(" ")),
            ("/0/entries/0/time",json!(2000)),("/0/entries/0/events",json!([])),
            ("/0/entries/0/events",json!({})),("/0/entries/0/events/0/id",json!("")),
            ("/0/entries/0/events/0/content",json!(" \n")),("/0/entries/0/events/0/content",Value::Null),
        ] {
            let mut value=timelines.clone();
            *value.pointer_mut(pointer).unwrap()=bad_value;
            invalid.push(value);
        }
        let mut duplicate=timelines.clone();duplicate[1]["id"]=duplicate[0]["id"].clone();invalid.push(duplicate);
        let mut duplicate=timelines.clone();duplicate[0]["entries"][1]["id"]=duplicate[0]["entries"][0]["id"].clone();invalid.push(duplicate);
        let mut duplicate=timelines.clone();duplicate[0]["entries"][1]["events"][1]["id"]=duplicate[0]["entries"][1]["events"][0]["id"].clone();invalid.push(duplicate);
        for value in invalid {
            let error=crud(&state,"PATCH",&path,json!({"name":"Must not change","outline":"Must not change","timelines":value})).unwrap_err();
            assert_eq!(error.0,StatusCode::BAD_REQUEST);
        }
        let saved=snapshot(&state,&pid).unwrap();
        assert_eq!(saved["project"]["name"],"Original");
        assert_eq!(saved["project"]["outline"],"保留大纲");
        assert_eq!(saved["project"]["timelines"],timelines);
        fs::remove_dir_all(state.root).unwrap();
    }
    #[test]
    fn configuration_survives_reload_and_rejects_invalid_documents() {
        let root=Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("tmp-codex-diagnostics").join(format!("project-config-{}",Uuid::new_v4()));
        storage::initialize_root(&root).unwrap();
        let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
        let created=crud(&state,"POST","projects",json!({"name":"Original"})).unwrap();
        let pid=created["id"].as_str().unwrap();let path=format!("projects/{pid}");
        let documents=json!([{"id":"world","title":"世界观","content":"# 雨夜\n故事背景"}]);
        crud(&state,"PATCH",&path,json!({"name":"新项目","outline":"起因、转折、结局","agents_md":"# 工作规范\n保持人物设定一致","documents":documents})).unwrap();
        let reopened=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
        let saved=crud(&reopened,"GET",&path,json!({})).unwrap();
        assert_eq!(saved["agents_md"],"# 工作规范\n保持人物设定一致");
        assert_eq!(saved["name"],"新项目");assert_eq!(saved["outline"],"起因、转折、结局");assert_eq!(saved["documents"],documents);
        let backup=root.join("config.spielberg-backup");
        project_backup::command(&reopened,&json!({"project_id":pid,"path":backup}),false).unwrap();
        let restored=project_backup::command(&reopened,&json!({"path":backup}),true).unwrap();
        let restored_pid=restored["id"].as_str().unwrap();
        let restored_config=snapshot(&reopened,restored_pid).unwrap();
        assert_eq!(restored_config["project"]["outline"],"起因、转折、结局");
        assert_eq!(restored_config["project"]["documents"],documents);
        assert_eq!(restored_config["project"]["agents_md"],saved["agents_md"]);
        crud(&reopened,"PATCH",&path,json!({"name":"Rename only"})).unwrap();
        assert_eq!(snapshot(&reopened,pid).unwrap()["project"]["documents"],documents);
        assert!(crud(&reopened,"PATCH",&path,json!({"documents":[{"id":"bad","title":"","content":""}]})).is_err());
        assert!(crud(&reopened,"PATCH",&path,json!({"outline":123})).is_err());
        assert!(crud(&reopened,"PATCH",&path,json!({"agents_md":123})).is_err());
        assert_eq!(snapshot(&reopened,pid).unwrap()["project"]["agents_md"],saved["agents_md"]);
        crud(&reopened,"PATCH",&path,json!({"agents_md":""})).unwrap();
        assert_eq!(snapshot(&reopened,pid).unwrap()["project"]["agents_md"],"");
        assert_eq!(crud(&reopened,"GET",&path,json!({})).unwrap()["documents"],documents);
        crud(&reopened,"PATCH",&path,json!({"outline":"","documents":[]})).unwrap();
        assert_eq!(snapshot(&reopened,pid).unwrap()["project"]["documents"],json!([]));
        assert_eq!(snapshot(&reopened,restored_pid).unwrap()["project"]["documents"],documents);
        fs::remove_dir_all(root).unwrap();
    }
}
