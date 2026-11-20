use super::*;
use std::collections::HashMap;

fn pack_directory(source:&Path,destination:&Path)->Result<(),String>{
    let file=fs::File::create(destination).map_err(|e|e.to_string())?;
    let encoder=flate2::write::GzEncoder::new(file,flate2::Compression::default());
    let mut archive=tar::Builder::new(encoder);
    let mut files=vec![source.join("manifest.json"),source.join("spielberg.sqlite")];
    files.extend(catalog::files_under(&source.join("assets"))?);
    for path in files {
        let name=path.strip_prefix(source).map_err(|e|e.to_string())?;
        archive.append_path_with_name(&path,name).map_err(|e|e.to_string())?;
    }
    archive.into_inner().map_err(|e|e.to_string())?.finish().map_err(|e|e.to_string())?;
    Ok(())
}

fn unpack_archive(source:&Path,destination:&Path)->Result<(),String>{
    let file=fs::File::open(source).map_err(|e|e.to_string())?;
    let decoder=flate2::read::GzDecoder::new(file);
    let mut archive=tar::Archive::new(decoder);
    fs::create_dir(destination).map_err(|e|e.to_string())?;
    let result=(||{
        for entry in archive.entries().map_err(|e|e.to_string())? {
            let mut entry=entry.map_err(|e|e.to_string())?;
            let path=entry.path().map_err(|e|e.to_string())?.into_owned();
            if path.components().any(|part|!matches!(part,std::path::Component::Normal(_))) {return Err("备份压缩包包含无效路径".into())}
            if !entry.header().entry_type().is_file(){return Err("备份压缩包包含非普通文件".into())}
            if path != Path::new("manifest.json") && path != Path::new("spielberg.sqlite") && !path.starts_with("assets/"){return Err("备份压缩包包含未知文件".into())}
            let target=destination.join(path);
            if target.exists(){return Err("备份压缩包包含重复文件".into())}
            fs::create_dir_all(target.parent().unwrap()).map_err(|e|e.to_string())?;
            std::io::copy(&mut entry,&mut fs::File::create(target).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
        }
        Ok(())
    })();
    if result.is_err(){let _=fs::remove_dir_all(destination);}
    result
}

fn rewrite(value:&mut Value, paths:&HashMap<String,String>, strip_secrets:bool) {
    match value {
        Value::String(text)=>{if let Some(next)=paths.get(text){*text=next.clone();}},
        Value::Array(items)=>for item in items {rewrite(item,paths,strip_secrets)},
        Value::Object(items)=>for (key,item) in items {
            if strip_secrets && ["api_key","apiKey","search_api_key","operation_api_keys","authorization","access_token"].contains(&key.as_str()) {*item=json!("")} else {rewrite(item,paths,strip_secrets)}
        },
        _=>{},
    }
}
fn rewrite_database(c:&Connection,paths:&HashMap<String,String>,strip_secrets:bool)->Result<(),String> {
    screenplays::rewrite_media_paths(c,paths)?;
    for (old,new) in paths { c.execute("UPDATE media SET path=? WHERE path=?",params![new,old]).map_err(|e|e.to_string())?; }
    for (table,key,columns) in [
        ("settings","key",vec!["value"]),("clip_scripts","clip_id",vec!["value"]),
        ("clip_options","clip_id",vec!["value"]),("scenes","id",vec!["generation_options"]),("generations","id",vec!["request_json","result_json"]),
        ("background_jobs","id",vec!["request_json","result_json","resume_json"]),
        ("agent_sessions","id",vec!["messages"]),
        ("agent_history_segments","rowid",vec!["messages"]),
    ] {
        // Agent history is installed lazily; older projects may not have it yet.
        let exists:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",[table],|r|r.get(0)).map_err(|e|e.to_string())?;
        if !exists {continue}
        for column in columns {
            let mut q=c.prepare(&format!("SELECT CAST({key} AS TEXT),{column} FROM {table} WHERE {column} IS NOT NULL")).map_err(|e|e.to_string())?;
            let rows=q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
            for (id,raw) in rows {
                if let Ok(mut value)=serde_json::from_str::<Value>(&raw) {
                    rewrite(&mut value,paths,strip_secrets);
                    if matches!(table,"agent_sessions" | "agent_history_segments") {
                        if let Some(messages)=value.as_array_mut() {
                            for message in messages {
                                // Tool results and model arguments are JSON encoded inside
                                // the message JSON. Preserve ordinary conversation text.
                                if message["role"]=="tool" {
                                    if let Some(content)=message.get_mut("content") {rewrite_encoded_json(content,paths,strip_secrets);}
                                }
                                if let Some(calls)=message.get_mut("tool_calls").and_then(Value::as_array_mut) {
                                    for call in calls {
                                        if let Some(arguments)=call.get_mut("function").and_then(|f|f.get_mut("arguments")) {rewrite_encoded_json(arguments,paths,strip_secrets);}
                                    }
                                }
                            }
                        }
                    }
                    c.execute(&format!("UPDATE {table} SET {column}=? WHERE {key}=?"),params![value.to_string(),id]).map_err(|e|e.to_string())?;
                }
            }
        }
    }
    Ok(())
}

fn rewrite_encoded_json(value:&mut Value,paths:&HashMap<String,String>,strip_secrets:bool) {
    if let Some(mut data)=value.as_str().and_then(|raw|serde_json::from_str::<Value>(raw).ok()) {
        rewrite(&mut data,paths,strip_secrets);
        *value=json!(data.to_string());
    }
}

fn export(c:&Connection,root:&Path,destination:&Path,name:&str,include_secrets:bool,workspace_models:Option<&Value>)->Result<Value,String> {
    catalog::no_running_jobs(c)?;
    if destination.exists(){return Err("备份目标已存在，请选择新的文件名称".into())}
    let parent=destination.parent().ok_or("备份目标无效")?.canonicalize().map_err(|e|e.to_string())?;
    if parent.starts_with(root.canonicalize().map_err(|e|e.to_string())?) {return Err("请选择项目目录之外的位置保存备份".into())}
    let staging=parent.join(format!(".spielberg-backup-{}",Uuid::new_v4()));
    fs::create_dir(&staging).map_err(|e|e.to_string())?;
    let result=(||{
        let database=staging.join("spielberg.sqlite");
        c.execute("VACUUM INTO ?",[database.to_string_lossy().as_ref()]).map_err(|e|e.to_string())?;
        let copy=Connection::open(&database).map_err(|e|e.to_string())?;
        if let Some(models) = workspace_models {
            copy.execute("INSERT INTO settings(key,value) VALUES('models',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [models.to_string()]).map_err(|e|e.to_string())?;
        }
        let mut paths=HashMap::new();
        // Include unregistered files too, so a full project backup is lossless.
        for source in catalog::files_under(&root.join("assets"))? {
            let relative=source.strip_prefix(root).map_err(|e|e.to_string())?;
            let target=staging.join(relative);
            fs::create_dir_all(target.parent().unwrap()).map_err(|e|e.to_string())?;
            fs::copy(&source,target).map_err(|e|e.to_string())?;
            paths.insert(source.to_string_lossy().to_string(),relative.to_string_lossy().replace('\\',"/"));
        }
        let mut q=copy.prepare("SELECT id,path FROM media WHERE purged_at IS NULL").map_err(|e|e.to_string())?;
        let assets=q.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
        for (id,path) in assets {
            if paths.contains_key(&path){continue}
            let source=Path::new(&path);
            if !source.is_file(){return Err(format!("素材文件缺失，备份未完成：{path}"))}
            let ext=source.extension().and_then(|e|e.to_str()).unwrap_or("bin");
            let relative=format!("assets/imported/{}-{id}.{ext}",Uuid::new_v4());
            let target=staging.join(&relative);
            fs::create_dir_all(target.parent().unwrap()).map_err(|e|e.to_string())?;
            fs::copy(source,target).map_err(|e|e.to_string())?;
            paths.insert(path,relative);
        }
        rewrite_database(&copy,&paths,!include_secrets)?;
        // Remove free pages containing the previous absolute paths or omitted keys.
        copy.execute_batch("VACUUM").map_err(|e|e.to_string())?;
        drop(q);drop(copy);
        let manifest=json!({"format":"spielberg-project","version":1,"name":name,"created_at":now(),"includes_api_keys":include_secrets});
        fs::write(staging.join("manifest.json"),serde_json::to_vec_pretty(&manifest).unwrap()).map_err(|e|e.to_string())?;
        let temporary=parent.join(format!(".spielberg-backup-{}",Uuid::new_v4()));
        let packed=pack_directory(&staging,&temporary);
        if packed.is_err(){let _=fs::remove_file(&temporary);packed?;}
        if let Err(error)=fs::rename(&temporary,destination){let _=fs::remove_file(&temporary);return Err(error.to_string())}
        fs::remove_dir_all(&staging).map_err(|e|e.to_string())?;
        Ok(json!({"path":destination}))
    })();
    if result.is_err(){let _=fs::remove_dir_all(&staging);}
    result
}

fn restore_directory(source:&Path,destination:&Path)->Result<String,String> {
    let manifest:Value=serde_json::from_slice(&fs::read(source.join("manifest.json")).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    if manifest["format"]!="spielberg-project" || manifest["version"]!=1 {return Err("不支持的 Spielberg 备份格式".into())}
    if destination.exists(){return Err("恢复目标已存在".into())}
    let source=source.canonicalize().map_err(|e|e.to_string())?;
    let database=source.join("spielberg.sqlite");
    if fs::symlink_metadata(&database).map_err(|e|e.to_string())?.file_type().is_symlink(){return Err("备份数据库不能是符号链接".into())}
    fs::create_dir_all(destination.join("assets")).map_err(|e|e.to_string())?;
    let result=(||{
        fs::copy(database,destination.join("spielberg.sqlite")).map_err(|e|e.to_string())?;
        let c=Connection::open(destination.join("spielberg.sqlite")).map_err(|e|e.to_string())?;
        let integrity:String=c.query_row("PRAGMA integrity_check",[],|r|r.get(0)).map_err(|e|e.to_string())?;
        if integrity!="ok"{return Err("备份数据库校验失败".into())}
        migrate(&c)?;
        let mut q=c.prepare("SELECT path FROM media WHERE purged_at IS NULL").map_err(|e|e.to_string())?;
        let media_paths=q.query_map([],|r|r.get::<_,String>(0)).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
        let mut paths=HashMap::new();
        for relative in media_paths {
            let path=Path::new(&relative);
            if path.is_absolute() || !path.starts_with("assets") || path.components().any(|part|!matches!(part,std::path::Component::Normal(_))) {return Err("备份包含无效素材路径".into())}
            let resolved=source.join(path).canonicalize().map_err(|_|format!("备份缺少素材：{relative}"))?;
            if !resolved.starts_with(&source) || !resolved.is_file(){return Err("备份素材超出备份目录".into())}
            paths.insert(relative.clone(),destination.join(path).to_string_lossy().to_string());
        }
        for file in catalog::files_under(&source.join("assets"))? {
            let relative=file.strip_prefix(&source).map_err(|e|e.to_string())?;
            let target=destination.join(relative);
            fs::create_dir_all(target.parent().unwrap()).map_err(|e|e.to_string())?;
            fs::copy(&file,target).map_err(|e|e.to_string())?;
        }
        for next in paths.values() {if !Path::new(next).is_file(){return Err("备份包含无法恢复的素材链接".into())}}
        rewrite_database(&c,&paths,false)?;
        c.execute("UPDATE background_jobs SET status='interrupted',resume_json=NULL,error='从备份恢复，请确认服务端任务状态后重新生成' WHERE status IN ('running','interrupted')",[]).map_err(|e|e.to_string())?;
        let invalid:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_check)",[],|r|r.get(0)).map_err(|e|e.to_string())?;
        if invalid{return Err("备份中的素材引用校验失败".into())}
        Ok(manifest["name"].as_str().unwrap_or("恢复的项目").to_string())
    })();
    if result.is_err(){let _=fs::remove_dir_all(destination);}
    result
}

pub fn restore(source:&Path,destination:&Path)->Result<String,String>{
    if source.is_dir(){return restore_directory(source,destination)}
    let parent=destination.parent().ok_or("恢复目标无效")?;
    fs::create_dir_all(parent).map_err(|e|e.to_string())?;
    let unpacked=parent.join(format!(".spielberg-restore-{}",Uuid::new_v4()));
    unpack_archive(source,&unpacked)?;
    let result=restore_directory(&unpacked,destination);
    let _=fs::remove_dir_all(unpacked);
    result
}

pub fn command(s:&AppState,v:&Value,restore_backup:bool)->Result<Value,String> {
    if restore_backup {
        let id=Uuid::new_v4().to_string();
        let destination=app_settings::projects_directory(s)?.join(&id);
        let name=restore(Path::new(&strv(v,"path")?),&destination)?;
        let p=json!({"id":id,"name":format!("{name} · 恢复"),"path":destination,"updated_at":"刚刚"});
        let registered = (|| {
            let mut all = registry(s)?;
            all.push(p.clone());
            save_registry(s, &all)
        })();
        if let Err(error) = registered {
            let _ = fs::remove_dir_all(&destination);
            return Err(error);
        }
        if let Err(error) = model_settings::seed_from_project(s, &destination) {
            eprintln!("项目已恢复，导入模型配置失败：{error}");
        }
        Ok(p)
    } else {
        let pid=project_id(v)?;
        let p=project(s,&pid)?;
        let workspace_models = model_settings::load(s)?;
        export(&db(s,&pid)?,Path::new(&strv(&p,"path")?),Path::new(&strv(v,"path")?),&strv(&p,"name")?,v["include_api_keys"].as_bool().unwrap_or(false),Some(&workspace_models))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_exports_workspace_channels_and_only_seeds_an_unconfigured_workspace() {
        let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let workspace = |name: &str| {
            let root = base.join(name);
            storage::initialize_root(&root).unwrap();
            AppState { root, guard: Default::default() }
        };
        let source = workspace("source");
        let target = workspace("target");
        let project = create_project(&source, &json!({"name":"Test"})).unwrap();
        let pid = project["id"].as_str().unwrap();
        let models = json!({"llm":{"base_url":"https://models.example/v1","api_key":"source-key","model":"workspace-model"}});
        model_settings::save(&source, &models).unwrap();
        let archive = base.join("test.spielberg-backup");
        command(&source, &json!({"path":archive,"project_id":pid}), false).unwrap();
        assert!(db(&source, pid).unwrap().query_row("SELECT 1 FROM settings WHERE key='models'", [], |row| row.get::<_,i64>(0)).optional().unwrap().is_none());

        command(&target, &json!({"path":archive}), true).unwrap();
        let imported = model_settings::load(&target).unwrap();
        assert_eq!(imported["llm"]["model"], "workspace-model");
        assert_eq!(imported["llm"]["api_key"], "");
        let saved = json!({"llm":{"base_url":"https://other.example/v1","model":"local-model"}});
        model_settings::save(&target, &saved).unwrap();
        command(&target, &json!({"path":archive}), true).unwrap();
        assert_eq!(model_settings::load(&target).unwrap(), saved);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn backup_roundtrip_preserves_files_relations_trash_and_remaps_history() {
        let base=std::env::temp_dir().join(Uuid::new_v4().to_string());let root=base.join("original");
        fs::create_dir_all(root.join("assets")).unwrap();
        let file=root.join("assets/portrait.png");fs::write(&file,b"image content").unwrap();
        fs::write(root.join("assets/unregistered.txt"),b"also backed up").unwrap();
        let c=Connection::open(root.join("spielberg.sqlite")).unwrap();migrate(&c).unwrap();
        c.execute("INSERT INTO media(id,name,path,kind,created_at) VALUES(1,'hero',?,'image','1'),(2,'trash',?,'image','1')",params![file.to_string_lossy(),file.to_string_lossy()]).unwrap();
        c.execute_batch("UPDATE media SET deleted_at='1' WHERE id=2;INSERT INTO assets(id,name,design_media_id,created_at) VALUES(1,'Hero',1,'1');").unwrap();
        c.execute("INSERT INTO settings VALUES('models',?)",[json!({"t2i":{"api_key":"secret-value","url":"http://model.local"}}).to_string()]).unwrap();
        c.execute("INSERT INTO settings VALUES('agent',?)",[json!({"api_key":"agent-secret","search_api_key":"search-secret","search_provider":"brave"}).to_string()]).unwrap();
        c.execute("INSERT INTO background_jobs(operation,status,prompt,created_at,updated_at,result_json) VALUES('image','completed','','1','1',?)",[json!({"id":1,"path":file,"kind":"image"}).to_string()]).unwrap();
        c.execute_batch("CREATE TABLE agent_sessions(id TEXT PRIMARY KEY,messages TEXT NOT NULL);
            CREATE TABLE agent_history_segments(session_id TEXT NOT NULL,start_index INTEGER NOT NULL,messages TEXT NOT NULL)").unwrap();
        let result=json!({"media":{"id":1,"path":file,"kind":"image"}}).to_string();
        let messages=json!([
            {"role":"user","content":"保留原始对话文字","images":["data:image/png;base64,aGVsbG8="],"image_media_ids":[1]},
            {"role":"assistant","content":"","tool_calls":[{"function":{"arguments":result}}]},
            {"role":"tool","tool_name":"app_action","arguments":{"operation":"generations/image"},"content":result}
        ]);
        c.execute("INSERT INTO agent_sessions VALUES('history',?)",[messages.to_string()]).unwrap();
        c.execute("INSERT INTO agent_history_segments VALUES('history',0,?)",[messages.to_string()]).unwrap();
        let shot_csv=format!("编号,景别,运镜,画面,描述\r\n001,中景,固定,{},\"逗号,与\"\"引号\"\"\n换行\"",file.to_string_lossy());

        let board=json!({"version":1,"nodes":[{"id":"image","kind":"media","ref_id":1,"x":30,"y":40}],"edges":[],"viewport":{"x":80,"y":80,"zoom":1}});
        c.execute_batch("INSERT INTO episodes(id,title,sort_order,created_at) VALUES(1,'画布剧集',0,'1'); INSERT INTO scenes(id,episode_id,title,created_at) VALUES(1,1,'画布场景','1'); INSERT INTO clips(id,episode_id,scene_id,title,sort_order,created_at,creation_mode) VALUES(1,1,1,'画布片段',0,'1','canvas');").unwrap();
        c.execute("INSERT INTO screenplays(title,content,format,created_at,updated_at,episode_id) VALUES('分镜',?,'csv','1','1',1)",[&shot_csv]).unwrap();
        c.execute("INSERT INTO clip_canvases VALUES(1,?,3)",[board.to_string()]).unwrap();
        c.execute("INSERT INTO clip_canvas_sources VALUES(1,1)",[]).unwrap();
        let backup=base.join("portable.spielberg-backup");export(&c,&root,&backup,"Test",false,None).unwrap();
        let extracted=base.join("extracted");unpack_archive(&backup,&extracted).unwrap();
        let copy=Connection::open(extracted.join("spielberg.sqlite")).unwrap();
        let portable:String=copy.query_row("SELECT messages FROM agent_sessions",[],|r|r.get(0)).unwrap();
        let portable:Value=serde_json::from_str(&portable).unwrap();
        let output:Value=serde_json::from_str(portable[2]["content"].as_str().unwrap()).unwrap();
        assert_eq!(output["media"]["path"],"assets/portrait.png");
        let raw:String=copy.query_row("SELECT value FROM settings WHERE key='models'",[],|r|r.get(0)).unwrap();assert!(!raw.contains("secret-value"));
        let agent_config:String=copy.query_row("SELECT value FROM settings WHERE key='agent'",[],|r|r.get(0)).unwrap();
        assert!(!agent_config.contains("agent-secret") && !agent_config.contains("search-secret"));
        assert!(agent_config.contains("brave"));
        assert_eq!(c.query_row("SELECT value FROM settings WHERE key='models'",[],|r|r.get::<_,String>(0)).unwrap().contains("secret-value"),true);
        assert!(!fs::read(extracted.join("spielberg.sqlite")).unwrap().windows(12).any(|bytes|bytes==b"secret-value"));
        let restored=base.join("restored");assert_eq!(restore(&backup,&restored).unwrap(),"Test");
        let restored_db=Connection::open(restored.join("spielberg.sqlite")).unwrap();
        let history:String=restored_db.query_row("SELECT messages FROM agent_sessions",[],|r|r.get(0)).unwrap();
        assert_eq!(restored_db.query_row("SELECT messages FROM agent_history_segments",[],|r|r.get::<_,String>(0)).unwrap(),history);
        let history:Value=serde_json::from_str(&history).unwrap();
        assert_eq!(history[0],messages[0]);
        for encoded in [&history[1]["tool_calls"][0]["function"]["arguments"],&history[2]["content"]] {
            let output:Value=serde_json::from_str(encoded.as_str().unwrap()).unwrap();
            assert_eq!(output["media"]["path"],json!(restored.join("assets/portrait.png")));
        }
        assert_eq!(c.query_row("SELECT messages FROM agent_sessions",[],|r|r.get::<_,String>(0)).unwrap(),messages.to_string());
        assert_eq!(catalog::usages(&restored_db,1).unwrap().len(),2);
        assert!(catalog::usages(&restored_db,1).unwrap().iter().any(|u|u["kind"]=="canvas"));
        assert_eq!(restored_db.query_row("SELECT draft FROM clip_canvases",[],|r|r.get::<_,String>(0)).unwrap(),board.to_string());
        assert_eq!(restored_db.query_row("SELECT revision FROM clip_canvases",[],|r|r.get::<_,i64>(0)).unwrap(),3);
        assert_eq!(catalog::list(&restored_db,&json!({"usage":"trash"})).unwrap()["total"],1);
        let path:String=restored_db.query_row("SELECT path FROM media WHERE id=1",[],|r|r.get(0)).unwrap();assert!(Path::new(&path).starts_with(&restored));assert_eq!(fs::read(path).unwrap(),b"image content");
        let restored_csv:String=restored_db.query_row("SELECT content FROM screenplays WHERE format='csv'",[],|r|r.get(0)).unwrap();
        assert!(!restored_csv.contains(root.to_string_lossy().as_ref()));
        assert!(restored_csv.contains(restored.to_string_lossy().as_ref()));
        assert!(restored_csv.contains("逗号,与\"\"引号\"\"\n换行"));
        assert_eq!(c.query_row("SELECT content FROM screenplays WHERE format='csv'",[],|r|r.get::<_,String>(0)).unwrap(),shot_csv);
        let history:String=restored_db.query_row("SELECT result_json FROM background_jobs",[],|r|r.get(0)).unwrap();assert!(!history.contains(root.to_string_lossy().as_ref()));assert!(history.contains(restored.to_string_lossy().as_ref()));
        assert!(restored.join("assets/unregistered.txt").is_file());
        let full=base.join("private.spielberg-backup");export(&c,&root,&full,"Test",true,None).unwrap();
        let full_extracted=base.join("full-extracted");unpack_archive(&full,&full_extracted).unwrap();
        let full_db=Connection::open(full_extracted.join("spielberg.sqlite")).unwrap();assert!(full_db.query_row("SELECT value FROM settings WHERE key='models'",[],|r|r.get::<_,String>(0)).unwrap().contains("secret-value"));
        drop(full_db);drop(copy);drop(c);drop(restored_db);fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn missing_assets_or_unsafe_restore_paths_fail_without_partial_project() {
        let base=std::env::temp_dir().join(Uuid::new_v4().to_string());let root=base.join("original");fs::create_dir_all(root.join("assets")).unwrap();
        let c=Connection::open(root.join("spielberg.sqlite")).unwrap();migrate(&c).unwrap();
        c.execute("INSERT INTO media(name,path,kind,created_at) VALUES('missing','/does-not-exist','image','1')",[]).unwrap();
        let backup=base.join("backup.spielberg-backup");assert!(export(&c,&root,&backup,"Test",false,None).is_err());assert!(!backup.exists());
        c.execute("DELETE FROM media",[]).unwrap();export(&c,&root,&backup,"Test",false,None).unwrap();
        let extracted=base.join("extracted");unpack_archive(&backup,&extracted).unwrap();
        let tampered=Connection::open(extracted.join("spielberg.sqlite")).unwrap();tampered.execute("INSERT INTO media(name,path,kind,created_at) VALUES('bad','assets/../../outside','image','1')",[]).unwrap();drop(tampered);
        let target=base.join("restore");assert!(restore(&extracted,&target).is_err());assert!(!target.exists());
        drop(c);fs::remove_dir_all(base).unwrap();
    }
}

// Publish the new registry path only after a complete, validated copy exists.
pub(crate) fn relocate(s:&AppState,v:&Value)->Result<Value,String> {
    let id=strv(v,"id")?;
    let mut items=registry(s)?;
    let index=items.iter().position(|p|p["id"]==id).ok_or("项目不存在")?;
    let source=PathBuf::from(strv(&items[index],"path")?).canonicalize().map_err(|e|e.to_string())?;
    let parent=PathBuf::from(strv(v,"path")?).canonicalize().map_err(|e|e.to_string())?;
    if !parent.is_dir() || parent.starts_with(&source) {return Err("请选择项目目录之外的目标文件夹".into())}
    let destination=parent.join(&id);
    if destination.exists(){return Err("目标文件夹中已存在同名项目目录".into())}
    let staging=parent.join(format!(".spielberg-transfer-{}",Uuid::new_v4()));
    let result=(||{
        let c=db(s,&id)?;
        export(&c,&source,&staging,items[index]["name"].as_str().unwrap_or("项目"),true,None)?;
        restore(&staging,&destination)?;
        items[index]["path"]=json!(destination);
        items[index]["updated_at"]=json!("刚刚");
        if let Err(e)=save_registry(s,&items){let _=fs::remove_dir_all(&destination);return Err(e)}
        Ok(items[index].clone())
    })();
    let _=fs::remove_file(staging);
    result
}

#[cfg(test)]
mod relocation_tests {
 use super::*;
 #[test]
 fn relocation_preserves_identity_and_source_and_rejects_overwrite() {
  let base=std::env::temp_dir().join(Uuid::new_v4().to_string());
  let state=AppState{root:base.join("registry"),guard:std::sync::Arc::new(Mutex::new(()))};
  fs::create_dir_all(&state.root).unwrap();
  let p=create_project(&state,&json!({"name":"Story"})).unwrap();
  let source=PathBuf::from(p["path"].as_str().unwrap());
  let file=source.join("assets/test.png");fs::write(&file,b"asset").unwrap();
  let c=db(&state,p["id"].as_str().unwrap()).unwrap();
  c.execute("INSERT INTO media(name,path,kind,created_at) VALUES('image',?,'image','1')",[file.to_string_lossy().as_ref()]).unwrap();drop(c);
  let target=base.join("target");fs::create_dir(&target).unwrap();
  let request=json!({"id":p["id"],"path":target});
  let moved=relocate(&state,&request).unwrap();assert_eq!(moved["id"],p["id"]);assert_eq!(moved["name"],p["name"]);
  assert!(file.exists());
  let c=db(&state,p["id"].as_str().unwrap()).unwrap();
  let path:String=c.query_row("SELECT path FROM media",[],|r|r.get(0)).unwrap();
  assert!(Path::new(&path).starts_with(target.canonicalize().unwrap()));assert_eq!(fs::read(path).unwrap(),b"asset");
  assert!(relocate(&state,&request).is_err());drop(c);fs::remove_dir_all(base).unwrap();
 }
}
