use super::*;

mod story_references;

pub fn install(c: &Connection) -> Result<(), String> {
    // Earlier migrations run before the asset tables are renamed.
    let asset_table = if c.prepare("SELECT id FROM assets LIMIT 0").is_ok() { "assets" } else { "roles" };
    let (image_links, asset_key) = if c.prepare("SELECT asset_id FROM asset_media LIMIT 0").is_ok() {
        ("asset_media", "asset_id")
    } else {
        ("role_media", "role_id")
    };
    let asset_sql = |sql: &str| sql.replace("REFERENCES roles(", &format!("REFERENCES {asset_table}("))
        .replace("FROM roles ", &format!("FROM {asset_table} ")).replace("JOIN roles ", &format!("JOIN {asset_table} "));
    c.execute_batch(&asset_sql("CREATE TABLE IF NOT EXISTS role_audio(role_id INTEGER NOT NULL REFERENCES roles(id) ON DELETE CASCADE,media_id INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,name TEXT NOT NULL,PRIMARY KEY(role_id,media_id));")).map_err(|e|e.to_string())?;
    let _ = c.execute("ALTER TABLE media ADD COLUMN deleted_at TEXT", []);
    let _ = c.execute("ALTER TABLE media ADD COLUMN purged_at TEXT", []);
    c.execute_batch("CREATE TABLE IF NOT EXISTS edit_projects(id TEXT PRIMARY KEY,name TEXT NOT NULL,draft TEXT NOT NULL DEFAULT '{}',status TEXT NOT NULL DEFAULT 'draft',created_at TEXT NOT NULL,updated_at TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS edit_sources(edit_id TEXT NOT NULL REFERENCES edit_projects(id) ON DELETE CASCADE,media_id INTEGER NOT NULL REFERENCES media(id),PRIMARY KEY(edit_id,media_id));
    CREATE TABLE IF NOT EXISTS edit_outputs(edit_id TEXT NOT NULL REFERENCES edit_projects(id) ON DELETE CASCADE,media_id INTEGER NOT NULL REFERENCES media(id),created_at TEXT NOT NULL,PRIMARY KEY(edit_id,media_id));").map_err(|e|e.to_string())?;
    let _=c.execute("ALTER TABLE edit_outputs ADD COLUMN request TEXT",[]);
    let clip_schema = c.prepare("SELECT id FROM clips LIMIT 0").is_ok();
    let episode_final_video = c.prepare("SELECT final_video_media_id FROM episodes LIMIT 0").is_ok();
    let view_sql:Option<String>=c.query_row("SELECT sql FROM sqlite_master WHERE type='view' AND name='asset_usage'",[],|r|r.get(0)).optional().map_err(|e|e.to_string())?;
    if view_sql.is_some_and(|sql|!sql.contains("edit_sources") || !sql.contains("role_audio") || episode_final_video && !sql.contains("final_video_media_id")){c.execute_batch("DROP VIEW asset_usage;").map_err(|e|e.to_string())?;}
    let mut view = asset_sql("CREATE INDEX IF NOT EXISTS media_active ON media(deleted_at,id);
    CREATE TABLE IF NOT EXISTS revisions(section TEXT PRIMARY KEY, version INTEGER NOT NULL DEFAULT 0);
    CREATE VIEW IF NOT EXISTS asset_usage AS
    SELECT design_media_id AS media_id,'role' AS kind,id AS target_id,name AS title,NULL AS episode_id,NULL AS episode_title,'资产主图' AS purpose FROM roles WHERE design_media_id IS NOT NULL
    UNION ALL SELECT rm.media_id,'role',r.id,r.name,NULL,NULL,'资产图片' FROM role_media rm JOIN roles r ON r.id=rm.role_id WHERE rm.media_id IS NOT r.design_media_id
    UNION ALL SELECT a.media_id,'role',r.id,r.name,NULL,NULL,'资产音频参考' FROM role_audio a JOIN roles r ON r.id=a.role_id
    UNION ALL SELECT cover_media_id,'episode',id,title,id,title,'剧集封面' FROM episodes WHERE cover_media_id IS NOT NULL
    UNION ALL SELECT s.first_media_id,'scene',s.id,s.title,e.id,e.title,'场景首帧' FROM scenes s JOIN episodes e ON e.id=s.episode_id WHERE s.first_media_id IS NOT NULL
    UNION ALL SELECT s.last_media_id,'scene',s.id,s.title,e.id,e.title,'场景尾帧' FROM scenes s JOIN episodes e ON e.id=s.episode_id WHERE s.last_media_id IS NOT NULL
    UNION ALL SELECT s.reference_media_id,'scene',s.id,s.title,e.id,e.title,'场景参考图' FROM scenes s JOIN episodes e ON e.id=s.episode_id WHERE s.reference_media_id IS NOT NULL
    UNION ALL SELECT DISTINCT CAST(j.value AS INTEGER),'scene',s.id,s.title,e.id,e.title,'场景参考图' FROM scene_options o JOIN scenes s ON s.id=o.scene_id JOIN episodes e ON e.id=s.episode_id JOIN json_each(CASE WHEN json_valid(o.value) THEN o.value ELSE '{}' END,'$.reference_media_ids') j WHERE CAST(j.value AS INTEGER) IS NOT s.reference_media_id
    UNION ALL SELECT DISTINCT CAST(j.value AS INTEGER),'scene',s.id,s.title,e.id,e.title,'场景参考视频' FROM scene_options o JOIN scenes s ON s.id=o.scene_id JOIN episodes e ON e.id=s.episode_id JOIN json_each(CASE WHEN json_valid(o.value) THEN o.value ELSE '{}' END,'$.reference_video_media_ids') j
    UNION ALL SELECT DISTINCT CAST(j.value AS INTEGER),'scene',s.id,s.title,e.id,e.title,'场景参考音频' FROM scene_options o JOIN scenes s ON s.id=o.scene_id JOIN episodes e ON e.id=s.episode_id JOIN json_each(CASE WHEN json_valid(o.value) THEN o.value ELSE '{}' END,'$.reference_audio_media_ids') j
    UNION ALL SELECT sv.media_id,'scene',s.id,s.title,e.id,e.title,CASE WHEN s.video_media_id=sv.media_id THEN '当前视频' ELSE '候选视频' END FROM scene_videos sv JOIN scenes s ON s.id=sv.scene_id JOIN episodes e ON e.id=s.episode_id
    UNION ALL SELECT es.media_id,'edit',p.id,p.name,NULL,NULL,'剪辑素材' FROM edit_sources es JOIN edit_projects p ON p.id=es.edit_id
    UNION ALL SELECT eo.media_id,'edit',p.id,p.name,NULL,NULL,'剪辑产出' FROM edit_outputs eo JOIN edit_projects p ON p.id=eo.edit_id")
        .replace("FROM role_media rm", &format!("FROM {image_links} rm"))
        .replace("rm.role_id", &format!("rm.{asset_key}"));
    let (clip_table, clip_videos, clip_scripts, clip_options) = if clip_schema {
        view = view.replace("'scene'", "'clip'").replace("场景", "片段").replace("scene_", "clip_").replace("FROM scenes s", "FROM clips s").replace("JOIN scenes s", "JOIN clips s");
        view.push_str("
            UNION ALL SELECT cs.media_id,'canvas',c.id,c.title,e.id,e.title,'画布素材' FROM clip_canvas_sources cs JOIN clips c ON c.id=cs.clip_id JOIN episodes e ON e.id=c.episode_id
            UNION ALL SELECT DISTINCT CAST(j.value AS INTEGER),'scene',s.id,s.title,e.id,e.title,'场景共享参考图' FROM scenes s JOIN episodes e ON e.id=s.episode_id JOIN json_each(CASE WHEN json_valid(s.reference_media_ids) THEN s.reference_media_ids ELSE '[]' END) j
            UNION ALL SELECT DISTINCT CAST(j.value AS INTEGER),'scene',s.id,s.title,e.id,e.title,'场景共享参考音频' FROM scenes s JOIN episodes e ON e.id=s.episode_id JOIN json_each(CASE WHEN json_valid(s.reference_audio_media_ids) THEN s.reference_audio_media_ids ELSE '[]' END) j
            UNION ALL SELECT DISTINCT CAST(j.value AS INTEGER),'scene',s.id,s.title,e.id,e.title,'场景参考视频' FROM scenes s JOIN episodes e ON e.id=s.episode_id JOIN json_each(CASE WHEN json_valid(s.generation_options) THEN s.generation_options ELSE '{}' END,'$.reference_video_media_ids') j
            UNION ALL SELECT CAST(json_extract(CASE WHEN json_valid(s.generation_options) THEN s.generation_options ELSE '{}' END,'$.first_media_id') AS INTEGER),'scene',s.id,s.title,e.id,e.title,'场景首帧' FROM scenes s JOIN episodes e ON e.id=s.episode_id
            UNION ALL SELECT CAST(json_extract(CASE WHEN json_valid(s.generation_options) THEN s.generation_options ELSE '{}' END,'$.last_media_id') AS INTEGER),'scene',s.id,s.title,e.id,e.title,'场景尾帧' FROM scenes s JOIN episodes e ON e.id=s.episode_id
            UNION ALL SELECT sv.media_id,'scene',s.id,s.title,e.id,e.title,CASE WHEN s.video_media_id=sv.media_id THEN '当前视频' ELSE '候选视频' END FROM scene_videos sv JOIN scenes s ON s.id=sv.scene_id JOIN episodes e ON e.id=s.episode_id");
        view.push_str(story_references::ADDITIONAL_USAGE);
        ("clips","clip_videos","clip_scripts","clip_options")
    } else { ("scenes","scene_videos","scene_scripts","scene_options") };
    if episode_final_video {
        view.push_str(" UNION ALL SELECT final_video_media_id,'episode',id,title,id,title,'剧集成片' FROM episodes WHERE final_video_media_id IS NOT NULL");
    }
    view.push(';');
    c.execute_batch(&view).map_err(|e|e.to_string())?;
    for (table, sections) in [
        ("media", vec!["media", "roles", "episodes"]), ("roles",vec!["roles"]),
        ("role_audio",vec!["roles"]), (image_links,vec!["roles"]), ("episodes",vec!["episodes"]), (clip_table,vec!["episodes"]),
        (clip_videos,vec!["episodes"]), (clip_scripts,vec!["episodes"]),
        (clip_options,vec!["episodes"]), ("prompts",vec!["prompts"]),
        ("settings",vec!["settings"]), ("background_jobs",vec!["jobs"]),
    ].into_iter().chain(clip_schema.then_some([("scenes",vec!["episodes"]),("scene_videos",vec!["episodes"])]).into_iter().flatten()) {
        let sql_table = if table == "roles" { asset_table } else { table };
        for section in &sections { c.execute("INSERT OR IGNORE INTO revisions(section) VALUES(?)",[section]).map_err(|e|e.to_string())?; }
        for event in ["INSERT", "UPDATE", "DELETE"] {
            let body = sections.iter().map(|section|format!("UPDATE revisions SET version=version+1 WHERE section='{section}';")).collect::<String>();
            c.execute_batch(&format!("CREATE TRIGGER IF NOT EXISTS revision_{table}_{event} AFTER {event} ON {sql_table} BEGIN {body} END;")).map_err(|e|e.to_string())?;
        }
    }
    // Foreign keys also need to reject references to soft-deleted assets.
    for (table, columns) in [("roles",vec!["design_media_id"]),("role_audio",vec!["media_id"]),(image_links,vec!["media_id"]),("episodes",vec!["cover_media_id"]),(clip_table,vec!["first_media_id","last_media_id","reference_media_id","video_media_id"]),(clip_videos,vec!["media_id"])]
        .into_iter().chain(clip_schema.then_some([("scenes",vec!["video_media_id"]),("scene_videos",vec!["media_id"])]).into_iter().flatten())
        .chain(episode_final_video.then_some(("episodes",vec!["final_video_media_id"]))) {
        let sql_table = if table == "roles" { asset_table } else { table };
        for event in ["INSERT","UPDATE"] {
            for column in &columns {
                let trigger = format!("active_{table}_{column}_{event}");
                let changed = if event == "UPDATE" { format!("NEW.{column} IS NOT OLD.{column} AND ") } else { String::new() };
                c.execute_batch(&format!("DROP TRIGGER IF EXISTS {trigger};
                    CREATE TRIGGER {trigger} BEFORE {event} ON {sql_table}
                    WHEN {changed}EXISTS(SELECT 1 FROM media WHERE id=NEW.{column} AND deleted_at IS NOT NULL)
                    BEGIN SELECT RAISE(ABORT,'素材已在回收站，请先恢复'); END;")).map_err(|e|e.to_string())?;
            }
        }
    }
    Ok(())
}

pub fn revisions(c: &Connection) -> Result<Value,String> {
    let mut q=c.prepare("SELECT section,version FROM revisions").map_err(|e|e.to_string())?;
    let rows=q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?))).map_err(|e|e.to_string())?;
    let mut result=json!({});
    for row in rows { let (key,value)=row.map_err(|e|e.to_string())?; result[if key=="roles" {"assets"} else {&key}]=json!(value); }
    Ok(result)
}

pub fn usages(c:&Connection, id:i64)->Result<Vec<Value>,String> {
    Ok(usages_by_id(c, &[id])?.remove(&id).unwrap_or_default())
}

fn usages_by_id(c: &Connection, ids: &[i64]) -> Result<std::collections::HashMap<i64, Vec<Value>>, String> {
    let mut q=c.prepare("SELECT media_id, kind, target_id, title, episode_id, episode_title, purpose,
        CASE WHEN kind='edit' THEN CAST(target_id AS TEXT) END
        FROM asset_usage WHERE media_id IN (SELECT value FROM json_each(?))
        ORDER BY media_id,kind,target_id,purpose,episode_id,episode_title,title").map_err(|e|e.to_string())?;
    let rows=q.query_map([json!(ids).to_string()],|r|{
        let kind=r.get::<_,String>(1)?;
        let mut usage=json!({"kind":if kind=="role" {"asset"} else {&kind},"target_id":if kind=="edit" {0} else {r.get::<_,i64>(2)?},
            "title":r.get::<_,String>(3)?,"episode_id":r.get::<_,Option<i64>>(4)?,"episode_title":r.get::<_,Option<String>>(5)?,
            "purpose":r.get::<_,String>(6)?.replace("角色","资产").replace("音色参考","音频参考")});
        if let Some(edit_id)=r.get::<_,Option<String>>(7)? { usage["edit_id"]=json!(edit_id); }
        Ok((r.get::<_,i64>(0)?, usage))
    }).map_err(|e|e.to_string())?;
    let mut result = std::collections::HashMap::<_, Vec<_>>::new();
    for row in rows {
        let (id, usage) = row.map_err(|e| e.to_string())?;
        result.entry(id).or_default().push(usage);
    }
    Ok(result)
}

pub fn delete_impact(c: &Connection, ids: &[i64]) -> Result<Value, String> {
    let mut uses = usages_by_id(c, ids)?;
    let items = ids.iter().map(|id| json!({"id": id, "uses": uses.remove(id).unwrap_or_default()})).collect::<Vec<_>>();
    Ok(json!({"items": items}))
}

pub fn list(c:&Connection,v:&Value)->Result<Value,String> {
    let filter=v["usage"].as_str().unwrap_or("all");
    let kind=v["kind"].as_str().unwrap_or("all");
    let search=v["query"].as_str().unwrap_or("").to_lowercase();
    let page=v["page"].as_i64().unwrap_or(1).max(1);
    let limit=v["limit"].as_i64().unwrap_or(24).clamp(1,60);
    let condition="m.purged_at IS NULL AND (?1='all' OR m.kind=?1) AND instr(lower(m.name),?2)>0 AND ((?3='trash' AND m.deleted_at IS NOT NULL) OR (?3!='trash' AND m.deleted_at IS NULL)) AND (?3 NOT IN ('used','unused') OR (?3='used' AND EXISTS(SELECT 1 FROM asset_usage u WHERE u.media_id=m.id)) OR (?3='unused' AND NOT EXISTS(SELECT 1 FROM asset_usage u WHERE u.media_id=m.id)))";
    let total:i64=c.query_row(&format!("SELECT COUNT(*) FROM media m WHERE {condition}"),params![kind,search,filter],|r|r.get(0)).map_err(|e|e.to_string())?;
    let mut q=c.prepare(&format!("SELECT m.id,m.name,m.path,m.kind,m.created_at,m.deleted_at,(SELECT COUNT(*) FROM asset_usage u WHERE u.media_id=m.id) FROM media m WHERE {condition} ORDER BY m.id DESC LIMIT ?4 OFFSET ?5")).map_err(|e|e.to_string())?;
    let items=q.query_map(params![kind,search,filter,limit,(page-1).saturating_mul(limit)],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"path":r.get::<_,String>(2)?,"kind":r.get::<_,String>(3)?,"created_at":r.get::<_,String>(4)?,"deleted_at":r.get::<_,Option<String>>(5)?,"usage_count":r.get::<_,i64>(6)?}))).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
    Ok(json!({"items":items,"total":total}))
}

pub fn no_running_jobs(c:&Connection)->Result<(),String> {
    let running:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM background_jobs WHERE status='running')",[],|r|r.get(0)).map_err(|e|e.to_string())?;
    if running { return Err("请等待后台任务结束后再操作".into()); }
    Ok(())
}

fn is_used(c: &Connection, id: i64) -> Result<bool, String> {
    c.query_row("SELECT EXISTS(SELECT 1 FROM asset_usage WHERE media_id=?)", [id], |row| row.get(0))
        .map_err(|e| e.to_string())
}

pub fn trash(c:&Connection,id:i64)->Result<(),String> {
    // A generating task may be reading an unassigned input asset.
    no_running_jobs(c)?;
    if is_used(c, id)? { return Err("素材仍被使用，请在用途明细中查看并解除引用".into()); }
    move_to_trash(c, id)
}

fn move_to_trash(c: &Connection, id: i64) -> Result<(), String> {
    if c.execute("UPDATE media SET deleted_at=? WHERE id=? AND deleted_at IS NULL AND purged_at IS NULL", params![now(), id]).map_err(|e| e.to_string())? != 1 {
        return Err("素材不存在或已在回收站".into());
    }
    Ok(())
}

pub fn owned_file(root:&Path,path:&Path)->Result<PathBuf,String> {
    let project=root.canonicalize().map_err(|e|e.to_string())?;
    let base=root.join("assets").canonicalize().map_err(|e|e.to_string())?;
    if !base.starts_with(&project){return Err("素材目录不能指向项目之外".into())}
    let resolved=path.canonicalize().map_err(|e|e.to_string())?;
    if !resolved.starts_with(&base) || !resolved.is_file() || fs::symlink_metadata(path).map_err(|e|e.to_string())?.file_type().is_symlink() { return Err("仅允许操作本项目 assets 目录中的普通文件".into()); }
    Ok(resolved)
}

pub fn restore(c: &mut Connection, id: i64) -> Result<(), String> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    let path: String = tx.query_row("SELECT path FROM media WHERE id=? AND deleted_at IS NOT NULL AND purged_at IS NULL", [id], |row| row.get(0))
        .optional().map_err(|e| e.to_string())?.ok_or("素材不在回收站")?;
    if !Path::new(&path).is_file() { return Err("素材文件缺失，无法恢复".into()); }
    tx.execute("UPDATE media SET deleted_at=NULL WHERE id=?", [id]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

pub fn purge(c: &mut Connection, root: &Path, id: i64) -> Result<(), String> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    no_running_jobs(&tx)?;
    let path: String = tx.query_row("SELECT path FROM media WHERE id=? AND deleted_at IS NOT NULL AND purged_at IS NULL", [id], |row| row.get(0))
        .optional().map_err(|e| e.to_string())?.ok_or("仅允许永久删除回收站素材")?;
    if is_used(&tx, id)? { return Err("素材仍被引用".into()); }
    purge_trashed(&tx, root, id, Path::new(&path))?;
    tx.commit().map_err(|e| e.to_string())
}

fn purge_trashed(c: &Connection, root: &Path, id: i64, path: &Path) -> Result<(), String> {
    // Keep the ID reserved so an old generation result cannot refer to a new asset.
    c.execute("UPDATE media SET purged_at=? WHERE id=?", params![now(), id]).map_err(|e| e.to_string())?;
    if path.try_exists().map_err(|e| e.to_string())? {
        let owned=owned_file(root,path)?;
        let mut q=c.prepare("SELECT path FROM media WHERE id!=? AND purged_at IS NULL").map_err(|e|e.to_string())?;
        let others=q.query_map([id],|r|r.get::<_,String>(0)).map_err(|e|e.to_string())?;
        let mut shared=false;
        for other in others {if Path::new(&other.map_err(|e|e.to_string())?).canonicalize().ok().as_ref()==Some(&owned){shared=true;break}}
        if !shared{fs::remove_file(owned).map_err(|e|e.to_string())?;}
    }
    Ok(())
}

pub fn batch_delete(c: &mut Connection, root: &Path, ids: &[i64], permanent: bool,
    reviewed: Option<&serde_json::Map<String, Value>>) -> Value {
    let items: Vec<_> = ids.iter().map(|&id| {
        let expected = reviewed.and_then(|reviewed| reviewed.get(&id.to_string()));
        match delete_one(c, root, id, permanent, expected) {
            Ok(None) => json!({"id": id, "status": "deleted"}),
            Ok(Some(reason)) => json!({"id": id, "status": "skipped", "error": reason}),
            Err(error) => json!({"id": id, "status": "failed", "error": error}),
        }
    }).collect();
    json!({"items": items})
}

fn delete_one(c: &mut Connection, root: &Path, id: i64, permanent: bool, expected: Option<&Value>) -> Result<Option<&'static str>, String> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    let row: Option<(String, bool, bool)> = tx.query_row(
        "SELECT path, deleted_at IS NOT NULL, purged_at IS NOT NULL FROM media WHERE id=?", [id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).optional().map_err(|e| e.to_string())?;
    let Some((path, trashed, purged)) = row else { return Ok(Some("素材已不存在")); };
    if purged { return Ok(Some("素材已永久删除")); }
    if permanent != trashed {
        return Ok(Some(if permanent { "素材当前不在回收站" } else { "素材已在回收站" }));
    }
    let detach = if let Some(expected) = expected {
        let expected = expected.as_array().ok_or("缺少已确认的素材用途")?;
        let uses = usages(&tx, id)?;
        // Another edit, or another deletion in this batch, can remove a reviewed use.
        if uses.iter().any(|usage| !expected.contains(usage)) {
            return Err("素材用途已变化，请核对最新用途后重试".into());
        }
        !uses.is_empty()
    } else {
        if is_used(&tx, id)? { return Ok(Some("素材仍被使用，请在用途明细中查看并解除引用")); }
        false
    };
    no_running_jobs(&tx)?;
    if detach {
        story_references::detach(&tx, id)?;
        canvas::detach_media(&tx, id)?;
        editor::detach_media(&tx, id)?;
        if is_used(&tx, id)? {
            return Err("素材仍有引用无法自动解除，请查看素材用途".into());
        }
    }
    if permanent {
        purge_trashed(&tx, root, id, Path::new(&path))?;
    } else {
        move_to_trash(&tx, id)?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(None)
}

pub fn files_under(dir:&Path)->Result<Vec<PathBuf>,String> {
    let mut result=vec![];
    if !dir.exists(){return Ok(result)}
    if fs::symlink_metadata(dir).map_err(|e|e.to_string())?.file_type().is_symlink(){return Err("不能扫描符号链接目录".into())}
    for entry in fs::read_dir(dir).map_err(|e|e.to_string())? {
        let entry=entry.map_err(|e|e.to_string())?;
        let kind=entry.file_type().map_err(|e|e.to_string())?;
        if kind.is_symlink(){continue}
        if kind.is_dir(){result.extend(files_under(&entry.path())?)}else if kind.is_file(){result.push(entry.path())}
    }
    Ok(result)
}

pub fn disk_scan(c:&Connection,root:&Path)->Result<Value,String> {
    no_running_jobs(c)?;
    let mut q=c.prepare("SELECT path FROM media WHERE purged_at IS NULL").map_err(|e|e.to_string())?;
    let known=q.query_map([],|r|r.get::<_,String>(0)).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
    let known:std::collections::HashSet<_>=known.iter().map(|p|Path::new(p).canonicalize().unwrap_or_else(|_|PathBuf::from(p))).collect();
    let mut files=vec![];
    for path in files_under(&root.join("assets"))? {
        if !known.contains(&path.canonicalize().map_err(|e|e.to_string())?) {
            let size=fs::metadata(&path).map_err(|e|e.to_string())?.len();
            files.push(json!({"path":path,"size":size}));
        }
    }
    let mut cache_bytes=0u64;
    for name in ["thumbnails","svg","waveforms"] {
        let cache=root.join(".cache").join(name);
        if cache.exists() && !cache.canonicalize().map_err(|e|e.to_string())?.starts_with(root.canonicalize().map_err(|e|e.to_string())?){return Err("缓存目录不能指向项目之外".into())}
        cache_bytes+=files_under(&cache)?.iter().filter_map(|p|fs::metadata(p).ok().map(|m|m.len())).sum::<u64>();
    }
    Ok(json!({"files":files,"cache_bytes":cache_bytes}))
}

pub fn cleanup(c:&Connection,root:&Path,v:&Value)->Result<Value,String> {
    let scan=disk_scan(c,root)?;
    let requested=v["files"].as_array().cloned().unwrap_or_default();
    let allowed=scan["files"].as_array().unwrap();
    let mut count=0;
    for file in requested {
        let path=file.as_str().ok_or("清理文件无效")?;
        if !allowed.iter().any(|item|item["path"]==path){continue}
        let source=owned_file(root,Path::new(path))?;
        let name=source.file_name().unwrap_or_default().to_string_lossy();
        let kind=match source.extension().and_then(|e|e.to_str()).unwrap_or("").to_ascii_lowercase().as_str(){"mp4"|"mov"|"webm"|"mkv"=>"video","png"|"jpg"|"jpeg"|"webp"|"gif"|"svg"=>"image","mp3"|"wav"|"m4a"|"aac"|"ogg"|"flac"=>"audio",_=>"file"};
        c.execute("INSERT INTO media(name,path,kind,created_at,deleted_at) VALUES(?,?,?,?,?)",params![name,path,kind,now(),now()]).map_err(|e|e.to_string())?;
        count+=1;
    }
    if v["clear_cache"].as_bool().unwrap_or(false) {
        for name in ["thumbnails","svg","waveforms"] {
            for path in files_under(&root.join(".cache").join(name))? { fs::remove_file(path).map_err(|e|e.to_string())?; }
        }
    }
    Ok(json!({"recycled":count}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture()->Connection {
        let c=Connection::open_in_memory().unwrap();migrate(&c).unwrap();
        c.execute_batch("INSERT INTO media(id,name,path,kind,created_at) VALUES(1,'hero','/hero.png','image','1'),(2,'clip','/clip.mp4','video','1');
        INSERT INTO assets(id,name,design_media_id,created_at) VALUES(1,'Hero',1,'1');
        INSERT INTO episodes(id,title,sort_order,created_at,cover_media_id) VALUES(1,'Episode',0,'1',1);
        INSERT INTO scenes(id,episode_id,title,created_at) VALUES(1,1,'Scene','1');
        INSERT INTO clips(id,episode_id,scene_id,title,sort_order,created_at,first_media_id,last_media_id,reference_media_id,video_media_id) VALUES(1,1,1,'Clip',0,'1',1,1,1,2);
        INSERT INTO clip_videos VALUES(1,2);").unwrap();c
    }
    #[test]
    fn usage_covers_all_references_and_deletion_is_guarded() {
        let c=fixture();
        let image=usages(&c,1).unwrap();
        assert_eq!(image.len(),5); // Main image is not duplicated as a gallery image.
        assert!(image.iter().any(|u|u["purpose"]=="剧集封面"));
        assert!(image.iter().any(|u|u["episode_title"]=="Episode"&&u["purpose"]=="片段参考图"));
        assert_eq!(usages(&c,2).unwrap()[0]["purpose"],"当前视频");
        assert!(trash(&c,1).is_err());assert!(trash(&c,2).is_err());
        c.execute_batch("UPDATE clips SET video_media_id=NULL;").unwrap();
        assert_eq!(usages(&c,2).unwrap()[0]["purpose"],"候选视频");
        c.execute_batch("DELETE FROM clip_videos;").unwrap();trash(&c,2).unwrap();
        assert!(media(&c,Some(2)).is_none());
        assert!(select_clip_asset_video(&c,1,2).is_err());
        assert!(c.execute("UPDATE clips SET video_media_id=2 WHERE id=1",[]).is_err());
        c.execute("UPDATE media SET deleted_at=NULL WHERE id=2",[]).unwrap();
        select_clip_asset_video(&c,1,2).unwrap();
    }
    #[test]
    fn optional_reference_usage_survives_existing_view_upgrade() {
        let c=fixture();
        c.execute_batch("DROP VIEW asset_usage; CREATE VIEW asset_usage AS SELECT 999 AS media_id;").unwrap();
        install(&c).unwrap();
        c.execute_batch("INSERT INTO media(id,name,path,kind,created_at) VALUES(3,'voice','/voice.wav','audio','1');
        INSERT INTO clip_options VALUES(1,'{\"reference_media_ids\":[1],\"reference_video_media_ids\":[2],\"reference_audio_media_ids\":[3]}');").unwrap();
        assert_eq!(usages(&c,1).unwrap().len(),5);
        assert!(usages(&c,2).unwrap().iter().any(|u|u["purpose"]=="片段参考视频"));
        assert_eq!(usages(&c,3).unwrap()[0]["purpose"],"片段参考音频");
        assert!(trash(&c,3).is_err());
        c.execute("DELETE FROM clip_options",[]).unwrap();trash(&c,3).unwrap();
    }
    #[test]
    fn filters_apply_before_pagination_and_revisions_track_only_changes() {
        let c=fixture();let before=revisions(&c).unwrap();
        assert_eq!(list(&c,&json!({"usage":"used"})).unwrap()["total"],2);
        assert_eq!(revisions(&c).unwrap(),before);
        for id in 3..=60 {c.execute("INSERT INTO media(id,name,path,kind,created_at) VALUES(?,'unused','/file','image','1')",[id]).unwrap();}
        trash(&c,60).unwrap();
        let page=list(&c,&json!({"usage":"unused","kind":"image","page":2,"limit":24})).unwrap();
        assert_eq!(page["total"],57);assert_eq!(page["items"].as_array().unwrap().len(),24);assert_eq!(page["items"][0]["id"],35);
        assert_eq!(list(&c,&json!({"usage":"trash"})).unwrap()["items"][0]["id"],60);
        assert_eq!(list(&c,&json!({"query":"%' OR 1=1 --"})).unwrap()["total"],0);
        let after=revisions(&c).unwrap();assert_eq!(after["settings"],before["settings"]);assert_ne!(after["media"],before["media"]);
        c.execute("INSERT INTO background_jobs(operation,status,prompt,created_at,updated_at) VALUES('image','running','','1','1')",[]).unwrap();
        assert!(trash(&c,59).is_err());
    }
    #[test]
    fn cleanup_is_reversible_and_purge_cannot_delete_external_files() {
        let root=std::env::temp_dir().join(Uuid::new_v4().to_string());fs::create_dir_all(root.join("assets")).unwrap();
        let file=root.join("assets/orphan.png");fs::write(&file,b"test").unwrap();
        let mut c=Connection::open_in_memory().unwrap();migrate(&c).unwrap();
        let scan=disk_scan(&c,&root).unwrap();assert_eq!(scan["files"].as_array().unwrap().len(),1);
        cleanup(&c,&root,&json!({"files":[file]})).unwrap();
        assert!(file.exists());assert_eq!(list(&c,&json!({"usage":"trash"})).unwrap()["total"],1);
        assert_eq!(disk_scan(&c,&root).unwrap()["files"].as_array().unwrap().len(),0);
        let id=c.last_insert_rowid();purge(&mut c,&root,id).unwrap();assert!(!file.exists());
        assert_eq!(list(&c,&json!({"usage":"trash"})).unwrap()["total"],0);
        // Purging reserves its ID, and never unlinks a file shared by another record.
        fs::write(&file,b"shared").unwrap();
        c.execute("INSERT INTO media(name,path,kind,created_at) VALUES('active',?,'image','1')",[file.to_string_lossy().as_ref()]).unwrap();
        assert!(c.last_insert_rowid()>id);
        let alias=root.join("assets/./orphan.png");
        c.execute("INSERT INTO media(name,path,kind,created_at,deleted_at) VALUES('alias',?,'image','1','1')",[alias.to_string_lossy().as_ref()]).unwrap();
        let alias_id=c.last_insert_rowid();purge(&mut c,&root,alias_id).unwrap();assert!(file.exists());
        let external=root.join("outside.png");fs::write(&external,b"keep").unwrap();
        c.execute("INSERT INTO media(name,path,kind,created_at,deleted_at) VALUES('external',?,'image','1','1')",[external.to_string_lossy().as_ref()]).unwrap();
        let external_id=c.last_insert_rowid();assert!(purge(&mut c,&root,external_id).is_err());assert!(external.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
