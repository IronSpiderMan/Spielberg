mod http;
mod editor;
mod audio_waveform;
mod canvas;
mod rest;
mod storyboard;
mod scenes;
mod scene_generation;
mod h3_prompt;
mod wan_prompt;
mod generation_http;
mod qianwen_video;
mod generation_channels;
mod model_settings;
mod tts;
mod asr;
mod qianwen_image;
mod screenplays;
pub use http::{Backend, default_data_dir, run};
mod storage;
mod catalog;
mod asset_relations;
#[cfg(test)]
mod asset_schema_tests;
mod project_backup;
mod project_deletion;
mod app_settings;
mod thumbnails;
mod svg;
mod agent;
mod agent_production_tools;
mod agent_tools;
mod skills;
mod server_assets { include!(concat!(env!("OUT_DIR"), "/server_assets.rs")); }
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}, sync::Mutex};
use uuid::Uuid;
use base64::Engine;

#[derive(Clone)]
struct AppState { root: PathBuf, guard: std::sync::Arc<Mutex<()>> }
fn now()->String { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs().to_string() }
fn registry_path(s:&AppState)->PathBuf{s.root.join("projects.json")}
fn registry(s:&AppState)->Result<Vec<Value>,String>{let p=registry_path(s);if !p.exists(){return Ok(vec![])}serde_json::from_str(&fs::read_to_string(p).map_err(|e|e.to_string())?).map_err(|e|e.to_string())}
fn save_registry(s: &AppState, projects: &[Value]) -> Result<(), String> {
    let contents = serde_json::to_vec_pretty(projects).map_err(|e| e.to_string())?;
    let temporary = s.root.join(format!("projects-{}.tmp", Uuid::new_v4()));
    let result = fs::write(&temporary, contents).and_then(|_| fs::rename(&temporary, registry_path(s)));
    if result.is_err() { let _ = fs::remove_file(&temporary); }
    result.map_err(|e| e.to_string())
}
fn project(s: &AppState, id: &str) -> Result<Value, String> {
    let project = registry(s)?.into_iter().find(|item| item["id"] == id).ok_or("项目不存在")?;
    project_deletion::require_available(&project)?;
    Ok(project)
}
const PROJECT_SCHEMA_VERSION:i64=21;
fn migrate(c:&Connection)->Result<(),String>{ migrate_to(c,PROJECT_SCHEMA_VERSION) }
fn migrate_to(c:&Connection,target:i64)->Result<(),String>{
 c.execute_batch("PRAGMA foreign_keys=ON;").map_err(|e|e.to_string())?;
 let version:i64=c.query_row("PRAGMA user_version",[],|r|r.get(0)).map_err(|e|e.to_string())?;
 if version>=target{return Ok(())}
 if version==20{
   c.execute_batch("BEGIN IMMEDIATE").map_err(|e|e.to_string())?;
   let result=(||{
     let version:i64=c.query_row("PRAGMA user_version",[],|r|r.get(0)).map_err(|e|e.to_string())?;
     if version==20 {
       c.execute_batch("DROP VIEW IF EXISTS asset_usage;").map_err(|e|e.to_string())?;
       catalog::install(c)?;
       c.execute_batch("UPDATE revisions SET version=version+1 WHERE section='media'; PRAGMA user_version=21;").map_err(|e|e.to_string())?;
     }
     c.execute_batch("COMMIT").map_err(|e|e.to_string())
   })();
   if result.is_err(){let _=c.execute_batch("ROLLBACK");}
   return result;
 }
 if version==19{
   c.execute_batch("BEGIN IMMEDIATE").map_err(|e|e.to_string())?;
   let result=(||{
     let version:i64=c.query_row("PRAGMA user_version",[],|r|r.get(0)).map_err(|e|e.to_string())?;
     if version==19 {
       c.execute_batch("ALTER TABLE episodes ADD COLUMN final_video_media_id INTEGER REFERENCES media(id);
         ALTER TABLE edit_projects ADD COLUMN episode_id INTEGER REFERENCES episodes(id) ON DELETE CASCADE;
         CREATE UNIQUE INDEX edit_projects_episode ON edit_projects(episode_id);").map_err(|e|e.to_string())?;
       catalog::install(c)?;
       c.execute_batch("UPDATE revisions SET version=version+1 WHERE section='episodes'; PRAGMA user_version=20;").map_err(|e|e.to_string())?;
     }
     c.execute_batch("COMMIT").map_err(|e|e.to_string())
   })();
   if result.is_err(){let _=c.execute_batch("ROLLBACK");}
   result?;return migrate_to(c,target);
 }
 if version==18{migrate_asset_media_table(c)?;return migrate_to(c,target)}
 if version==17{migrate_role_media_names(c)?;return migrate_to(c,target)}
 if version==16{scenes::migrate(c)?;return migrate_to(c,target)}
 if version==15{
   c.execute_batch("BEGIN IMMEDIATE").map_err(|e|e.to_string())?;
   let result=(||{
     let legacy:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='roles')",[],|r|r.get(0)).map_err(|e|e.to_string())?;
     if legacy {
       // SQLite updates foreign keys, views and trigger bodies along with the table.
       // Keep asset IDs and existing role_media / role_audio links intact.
       c.execute_batch("ALTER TABLE roles RENAME TO assets;").map_err(|e|e.to_string())?;
     }
     asset_relations::install(c)?;
     c.execute_batch("PRAGMA user_version=16; COMMIT").map_err(|e|e.to_string())
   })();
   if result.is_err(){let _=c.execute_batch("ROLLBACK");}
   result?;return migrate_to(c,target);
 }
 if version==14{
   c.execute_batch("BEGIN IMMEDIATE").map_err(|e|e.to_string())?;
   let result=(||{
     let table=if c.prepare("SELECT id FROM assets LIMIT 0").is_ok(){"assets"}else{"roles"};
     if c.prepare(&format!("SELECT category FROM {table} LIMIT 0")).is_err(){
       c.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN category TEXT NOT NULL DEFAULT 'person' CHECK(category IN ('person','location','object','creature','vehicle','other'));")).map_err(|e|e.to_string())?;
     }
     c.execute_batch("UPDATE revisions SET version=version+1 WHERE section='roles'; PRAGMA user_version=15; COMMIT").map_err(|e|e.to_string())
   })();
   if result.is_err(){let _=c.execute_batch("ROLLBACK");}
   result?;return migrate_to(c,target);
 }
 if version==13{
   c.execute_batch("BEGIN IMMEDIATE").map_err(|e|e.to_string())?;
   let result=(||{
     let table=if c.prepare("SELECT id FROM assets LIMIT 0").is_ok(){"assets"}else{"roles"};
     if c.prepare(&format!("SELECT enabled FROM {table} LIMIT 0")).is_err(){
       c.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0,1));")).map_err(|e|e.to_string())?;
     }
     c.execute_batch("UPDATE revisions SET version=version+1 WHERE section='roles'; PRAGMA user_version=14; COMMIT").map_err(|e|e.to_string())
   })();
   if result.is_err(){let _=c.execute_batch("ROLLBACK");}
   result?;return migrate_to(c,target);
 }
 if version==12{c.execute_batch("BEGIN IMMEDIATE").map_err(|e|e.to_string())?;let result=(||{catalog::install(c)?;c.execute_batch("PRAGMA user_version=13; COMMIT").map_err(|e|e.to_string())})();if result.is_err(){let _=c.execute_batch("ROLLBACK");}result?;return migrate_to(c,target)}
 if version==11{screenplays::install_single_documents(c)?;return migrate_to(c,target)}
 if version==10{screenplays::install_episodes(c)?;return migrate_to(c,target)}
 if version==9{
   c.execute_batch("BEGIN IMMEDIATE").map_err(|e|e.to_string())?;
   let result=(||{canvas::install_scenes(c)?;c.execute_batch("PRAGMA user_version=10; COMMIT").map_err(|e|e.to_string())})();
   if result.is_err(){let _=c.execute_batch("ROLLBACK");}
   result?;return migrate_to(c,target);
 }
 if version==8{
   c.execute_batch("BEGIN IMMEDIATE").map_err(|e|e.to_string())?;
   let result=(||{canvas::install(c)?;c.execute_batch("PRAGMA user_version=9; COMMIT").map_err(|e|e.to_string())})();
   if result.is_err(){let _=c.execute_batch("ROLLBACK");}
   result?;return migrate_to(c,target);
 }
 if version==7{c.execute_batch("ALTER TABLE scenes ADD COLUMN prompt TEXT NOT NULL DEFAULT ''; PRAGMA user_version=8;").map_err(|e|e.to_string())?;return migrate_to(c,target)}
 if version==6{
   c.execute_batch("BEGIN IMMEDIATE").map_err(|e|e.to_string())?;
   let result=(||{catalog::install(c)?;c.execute_batch("PRAGMA user_version=7; COMMIT").map_err(|e|e.to_string())})();
   if result.is_err(){let _=c.execute_batch("ROLLBACK");}
   result?;return migrate_to(c,target);
 }
 if version==5{screenplays::install_format(c)?;return migrate_to(c,target)}
 if version==4{screenplays::install(c)?;screenplays::install_format(c)?;return migrate_to(c,target)}
 if version==3 {c.execute_batch("ALTER TABLE episodes ADD COLUMN storyboard TEXT NOT NULL DEFAULT 'null'; PRAGMA user_version=4;").map_err(|e|e.to_string())?;return migrate_to(c,target)}
 c.execute_batch("PRAGMA foreign_keys=ON;
 CREATE TABLE IF NOT EXISTS media(id INTEGER PRIMARY KEY,name TEXT NOT NULL,path TEXT NOT NULL,kind TEXT NOT NULL,created_at TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS roles(id INTEGER PRIMARY KEY,name TEXT NOT NULL,description TEXT NOT NULL DEFAULT '',design_media_id INTEGER REFERENCES media(id),created_at TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS role_audio(role_id INTEGER NOT NULL REFERENCES roles(id) ON DELETE CASCADE,media_id INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,name TEXT NOT NULL,PRIMARY KEY(role_id,media_id));
 CREATE TABLE IF NOT EXISTS role_media(role_id INTEGER NOT NULL REFERENCES roles(id) ON DELETE CASCADE,media_id INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,PRIMARY KEY(role_id,media_id));
 CREATE TABLE IF NOT EXISTS episodes(id INTEGER PRIMARY KEY,title TEXT NOT NULL,description TEXT NOT NULL DEFAULT '',sort_order INTEGER NOT NULL,created_at TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS scenes(id INTEGER PRIMARY KEY,episode_id INTEGER NOT NULL REFERENCES episodes(id) ON DELETE CASCADE,title TEXT NOT NULL,description TEXT NOT NULL DEFAULT '',sort_order INTEGER NOT NULL,first_media_id INTEGER REFERENCES media(id),last_media_id INTEGER REFERENCES media(id),reference_media_id INTEGER REFERENCES media(id),created_at TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS prompts(id INTEGER PRIMARY KEY,name TEXT NOT NULL,content TEXT NOT NULL DEFAULT '',category TEXT NOT NULL DEFAULT '通用',created_at TEXT NOT NULL,updated_at TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS generations(id INTEGER PRIMARY KEY,operation TEXT NOT NULL,status TEXT NOT NULL,prompt TEXT NOT NULL,request_json TEXT NOT NULL,result_json TEXT,error TEXT,created_at TEXT NOT NULL,updated_at TEXT NOT NULL);").map_err(|e|e.to_string())?;let _=c.execute("ALTER TABLE episodes ADD COLUMN cover_media_id INTEGER REFERENCES media(id)",[]);let _=c.execute("ALTER TABLE scenes ADD COLUMN video_media_id INTEGER REFERENCES media(id)",[]);c.execute_batch("CREATE TABLE IF NOT EXISTS scene_videos(scene_id INTEGER NOT NULL REFERENCES scenes(id) ON DELETE CASCADE,media_id INTEGER NOT NULL REFERENCES media(id),PRIMARY KEY(scene_id,media_id));
CREATE TABLE IF NOT EXISTS background_jobs(id INTEGER PRIMARY KEY,operation TEXT NOT NULL,status TEXT NOT NULL,prompt TEXT NOT NULL,created_at TEXT NOT NULL,updated_at TEXT NOT NULL,result_json TEXT,error TEXT);
CREATE INDEX IF NOT EXISTS background_jobs_order ON background_jobs(CAST(created_at AS INTEGER) DESC,id DESC);
CREATE INDEX IF NOT EXISTS background_jobs_status_order ON background_jobs(status,CAST(created_at AS INTEGER) DESC,id DESC);
CREATE TABLE IF NOT EXISTS scene_scripts(scene_id INTEGER PRIMARY KEY REFERENCES scenes(id) ON DELETE CASCADE,value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS scene_options(scene_id INTEGER PRIMARY KEY REFERENCES scenes(id) ON DELETE CASCADE,value TEXT NOT NULL);
INSERT OR IGNORE INTO scene_videos SELECT id,video_media_id FROM scenes WHERE video_media_id IS NOT NULL;").map_err(|e|e.to_string())?;let _=c.execute("ALTER TABLE background_jobs ADD COLUMN resume_json TEXT",[]);let _=c.execute("ALTER TABLE background_jobs ADD COLUMN request_json TEXT",[]);catalog::install(c)?;c.execute_batch("ALTER TABLE episodes ADD COLUMN storyboard TEXT NOT NULL DEFAULT 'null'; PRAGMA user_version=4").map_err(|e|e.to_string())?;screenplays::install(c)?;screenplays::install_format(c)?;migrate_to(c,target)}
fn db(s: &AppState, id: &str) -> Result<Connection, String> {
    let project = project(s, id)?;
    let path = project["path"].as_str().ok_or("无效项目路径")?;
    project_database(Path::new(path))
}
fn project_database(path: &Path) -> Result<Connection, String> {
    let connection = storage::open_database(path).map_err(|e| e.to_string())?;
    connection.busy_timeout(std::time::Duration::from_secs(10)).map_err(|e| e.to_string())?;
    migrate(&connection)?;
    Ok(connection)
}
fn strv(v:&Value,k:&str)->Result<String,String>{v.get(k).and_then(Value::as_str).map(str::to_string).ok_or(format!("缺少字段 {k}"))}
fn intv(v:&Value,k:&str)->Result<i64,String>{v.get(k).and_then(Value::as_i64).ok_or(format!("缺少字段 {k}"))}
fn opti(v:&Value,k:&str)->Option<i64>{v.get(k).and_then(Value::as_i64)}
fn touch(s:&AppState, id:&str) {
  if let Ok(mut items) = registry(s) {
    for item in &mut items {
      if item["id"] == id { item["updated_at"] = Value::String("刚刚".into()); }
    }
    let _ = save_registry(s, &items);
  }
}
fn media(c:&Connection,id:Option<i64>)->Option<Value>{id.and_then(|x|c.query_row("SELECT id,name,path,kind,created_at FROM media WHERE id=? AND deleted_at IS NULL",[x],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"path":r.get::<_,String>(2)?,"kind":r.get::<_,String>(3)?,"created_at":r.get::<_,String>(4)?}))).optional().ok().flatten())}
fn clip_videos(c:&Connection,id:i64)->Result<Vec<Value>,String>{let mut q=c.prepare("SELECT media_id FROM clip_videos WHERE clip_id=? ORDER BY media_id").map_err(|e|e.to_string())?;let ids=q.query_map([id],|r|r.get::<_,i64>(0)).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;Ok(ids.into_iter().filter_map(|id|media(c,Some(id))).collect())}
fn clip_options(c:&Connection,id:i64)->Result<Value,String>{let raw=c.query_row("SELECT value FROM clip_options WHERE clip_id=?",[id],|r|r.get::<_,String>(0)).optional().map_err(|e|e.to_string())?;Ok(raw.and_then(|v|serde_json::from_str::<Value>(&v).ok()).filter(Value::is_object).unwrap_or(json!({"first":true,"last":true,"reference":false})))}
fn attach_clip_video(c:&Connection,clip:i64,mid:i64)->Result<(),String>{c.execute("INSERT INTO clip_videos(clip_id,media_id) VALUES(?,?)",params![clip,mid]).map_err(|e|e.to_string())?;c.execute("UPDATE clips SET video_media_id=COALESCE(video_media_id,?) WHERE id=?",params![mid,clip]).map_err(|e|e.to_string())?;Ok(())}
fn snapshot(s:&AppState,pid:&str)->Result<Value,String>{snapshot_changes(s,pid,&Value::Null)}
fn snapshot_changes(s:&AppState,pid:&str,known:&Value)->Result<Value,String>{
 let p=project(s,pid)?;let mut connection=db(s,pid)?;snapshot_database(&mut connection,p,known,&model_settings::load(s)?)
}
fn snapshot_database(connection:&mut Connection,p:Value,known:&Value,settings:&Value)->Result<Value,String>{
 let c=connection.transaction().map_err(|e|e.to_string())?;
 let mut versions=catalog::revisions(&c)?;
 versions["settings"]=json!(model_settings::revision(settings,&versions["settings"]));
 let mut p=p;
 let raw:Option<String>=c.query_row("SELECT value FROM settings WHERE key='project_config'",[],|r|r.get(0)).optional().map_err(|e|e.to_string())?;
 let config:Value=raw.and_then(|raw|serde_json::from_str(&raw).ok()).unwrap_or(json!({}));
 p["agents_md"]=config.get("agents_md").cloned().unwrap_or(json!(""));
 p["outline"]=config.get("outline").cloned().unwrap_or(json!(""));
 p["documents"]=config.get("documents").cloned().unwrap_or(json!([]));
 p["timelines"]=config.get("timelines").cloned().unwrap_or(json!([]));
 let mut result=json!({"project":p,"revisions":versions});
 if known["asset_relations"]!=versions["asset_relations"] || known.is_null() {
   result["asset_relations"]=asset_relations::list(&c)?;
 }
 if known["media"]!=versions["media"] || known.is_null() { let media_items={let mut q=c.prepare("SELECT id,name,path,kind,created_at FROM media WHERE deleted_at IS NULL ORDER BY id DESC").map_err(|e|e.to_string())?;let rows=q.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"path":r.get::<_,String>(2)?,"kind":r.get::<_,String>(3)?,"created_at":r.get::<_,String>(4)?}))).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;rows};
 result["media"]=json!(media_items); }
 if known["assets"]!=versions["assets"] || known.is_null() { let mut roles=Vec::new();let mut qr=c.prepare("SELECT id,name,description,design_media_id,enabled,category FROM assets ORDER BY id DESC").map_err(|e|e.to_string())?;for x in qr.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,Option<i64>>(3)?,r.get::<_,bool>(4)?,r.get::<_,String>(5)?))).map_err(|e|e.to_string())?{let(id,name,description,design,enabled,category)=x.map_err(|e|e.to_string())?;let images=asset_images(&c,id,design)?;roles.push(json!({"id":id,"name":name,"description":description,"enabled":enabled,"category":category,"design_media_id":design,"images":images,"audios":role_audios(&c,id)?}));}
 result["assets"]=json!(roles); }
 if known["episodes"]!=versions["episodes"] || known.is_null() {
   result["episodes"]=json!(rest::list_episodes(&c)?);
 }
 if known["prompts"]!=versions["prompts"] || known.is_null() { let mut qp=c.prepare("SELECT id,name,content,category FROM prompts ORDER BY id DESC").map_err(|e|e.to_string())?;let prompts=qp.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"content":r.get::<_,String>(2)?,"category":r.get::<_,String>(3)?}))).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
 result["prompts"]=json!(prompts); }
 if known["screenplays"]!=versions["screenplays"] || known.is_null() { result["screenplays"]=json!(screenplays::list(&c)?); }
 if known["settings"]!=versions["settings"] || known.is_null() { result["settings"]=generation_channels::normalize(settings); }
 c.commit().map_err(|e|e.to_string())?;Ok(result)
}
fn project_folder_name(name: &str) -> String {
    let mut folder = String::new();
    for character in name.trim().chars() {
        let character = if character.is_control() || "<>:\"/\\|?*".contains(character) { '_' } else { character };
        // Leave room for a reserved-name prefix and the collision suffix.
        if folder.len() + character.len_utf8() > 240 { break; }
        folder.push(character);
    }
    let folder = folder.trim_end_matches([' ', '.']);
    if folder.is_empty() { return "项目".into(); }

    let stem = folder.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered_device = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || matches!(numbered_device, Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
    {
        return format!("_{folder}");
    }
    folder.to_owned()
}

fn create_project(s: &AppState, v: &Value) -> Result<Value, String> {
    let name = strv(v, "name")?;
    if name.trim().is_empty() { return Err("项目名称不能为空".into()); }
    let mut all = registry(s)?;
    let parent = if let Some(directory) = v.get("directory").filter(|directory| !directory.is_null()) {
        let directory = Path::new(directory.as_str().ok_or("项目位置必须是目录路径")?);
        if !directory.is_absolute() { return Err("请输入项目位置的完整绝对路径".into()); }
        if !directory.is_dir() { return Err("请选择有效的项目位置文件夹".into()); }
        directory.canonicalize().map_err(|e| format!("无法访问项目位置：{e}"))?
    } else {
        let directory = app_settings::projects_directory(s)?;
        fs::create_dir_all(&directory).map_err(|e| format!("无法创建项目存储目录：{e}"))?;
        std::path::absolute(directory).map_err(|e| format!("无法获取项目存储目录：{e}"))?
    };

    let folder = project_folder_name(&name);
    let mut suffix = 1u32;
    let path = loop {
        let path = if suffix == 1 { parent.join(&folder) } else { parent.join(format!("{folder} ({suffix})")) };
        match fs::create_dir(&path) {
            Ok(()) => break path,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                suffix = suffix.checked_add(1).ok_or("无法为项目分配文件夹名称")?;
            }
            Err(e) => return Err(format!("无法创建项目文件夹：{e}")),
        }
    };

    let result = (|| {
        fs::create_dir(path.join("assets")).map_err(|e| format!("无法创建项目素材目录：{e}"))?;
        let connection = storage::open_database(&path).map_err(|e| format!("无法初始化项目数据库：{e}"))?;
        migrate(&connection)?;
        let project = json!({"id": Uuid::new_v4().to_string(), "name": name, "path": path, "updated_at": "刚刚"});
        all.push(project.clone());
        save_registry(s, &all).map_err(|e| format!("无法保存项目列表：{e}"))?;
        Ok(project)
    })();
    if let Err(error) = result {
        if let Err(cleanup) = fs::remove_dir_all(&path) {
            return Err(format!("{error}。无法清理新建项目文件夹：{cleanup}"));
        }
        return Err(error);
    }
    result
}

#[cfg(test)]
mod project_creation_tests {
    use super::*;

    fn state() -> AppState {
        let root = std::env::temp_dir().join(format!("spielberg-create-{}", Uuid::new_v4()));
        storage::initialize_root(&root).unwrap();
        AppState { root, guard: std::sync::Arc::new(Mutex::new(())) }
    }

    #[test]
    fn creates_named_folders_in_default_and_explicit_locations() {
        let state = state();
        let default = rest::crud(&state, "POST", "projects", json!({"name":"作品"})).unwrap();
        assert_eq!(default["path"], json!(state.root.join("projects/作品")));

        let parent = state.root.join("selected");
        fs::create_dir_all(parent.join("作品")).unwrap();
        fs::write(parent.join("作品/existing.txt"), "existing").unwrap();
        fs::write(parent.join("作品 (2)"), "existing file").unwrap();
        let selected = rest::crud(&state, "POST", "projects", json!({"name":"作品","directory":parent})).unwrap();
        let path = parent.canonicalize().unwrap().join("作品 (3)");
        assert_eq!(selected["path"], json!(path));
        assert_eq!(selected["name"], "作品");
        assert!(Uuid::parse_str(selected["id"].as_str().unwrap()).is_ok());
        assert!(path.join("spielberg.sqlite").is_file());
        assert!(path.join("assets").is_dir());
        assert_eq!(fs::read_to_string(parent.join("作品/existing.txt")).unwrap(), "existing");
        assert_eq!(fs::read_to_string(parent.join("作品 (2)")).unwrap(), "existing file");
        assert_eq!(open_project(&state, &json!({"path":path})).unwrap(), selected);
        let picker_path = parent.join(".").join("作品 (3)");
        assert_eq!(open_project(&state, &json!({"path":picker_path})).unwrap(), selected);
        assert_eq!(registry(&state).unwrap(), vec![default, selected]);
        fs::remove_dir_all(state.root).unwrap();
    }

    #[test]
    fn folder_names_are_portable_and_invalid_locations_do_not_create_projects() {
        assert_eq!(project_folder_name("场景/第一幕\\夜：雨."), "场景_第一幕_夜：雨");
        assert_eq!(project_folder_name("NUL.txt"), "_NUL.txt");
        assert_eq!(project_folder_name("COM¹"), "_COM¹");
        assert_eq!(project_folder_name(".."), "项目");
        assert_eq!(project_folder_name(&"截".repeat(100)), "截".repeat(80));

        let state = state();
        let missing = state.root.join("missing");
        for directory in [json!("relative/path"), json!(missing), json!(42)] {
            assert!(rest::crud(&state, "POST", "projects", json!({"name":"作品","directory":directory})).is_err());
        }
        assert!(!missing.exists());
        assert!(registry(&state).unwrap().is_empty());
        fs::remove_dir_all(state.root).unwrap();
    }

    #[test]
    fn rolls_back_new_project_when_registration_fails() {
        let mut state = state();
        let parent = state.root.join("projects");
        let existing = parent.join("作品");
        fs::create_dir(&existing).unwrap();
        fs::write(existing.join("existing.txt"), "existing").unwrap();
        state.root = state.root.join("missing-registry-root");

        let error = create_project(&state, &json!({"name":"作品","directory":parent})).unwrap_err();
        assert!(error.starts_with("无法保存项目列表"));
        assert!(!parent.join("作品 (2)").exists());
        assert_eq!(fs::read_to_string(existing.join("existing.txt")).unwrap(), "existing");
        fs::remove_dir_all(state.root.parent().unwrap()).unwrap();
    }
}

fn open_project(s: &AppState, v: &Value) -> Result<Value, String> {
    let path = PathBuf::from(strv(v, "path")?);
    if !path.is_dir() { return Err("请选择有效的项目文件夹".into()); }
    if path.join("manifest.json").is_file() { return Err("这是备份文件夹，请使用「从备份恢复」".into()); }
    if !storage::is_project(&path) { return Err("此文件夹不包含 Spielberg 项目数据库".into()); }
    let mut all = registry(s)?;
    let registered_path = path.to_string_lossy();
    let canonical = path.canonicalize().ok();
    project_deletion::require_not_staged(&all, &path, canonical.as_deref())?;
    let existing = all.iter().find(|item| {
        item["path"].as_str().is_some_and(|stored| {
            stored == registered_path || canonical.as_ref().is_some_and(|current| {
                Path::new(stored).canonicalize().is_ok_and(|previous| previous == *current)
            })
        })
    });
    if let Some(project) = existing {
        project_deletion::require_available(project)?;
    }
    fs::create_dir_all(path.join("assets")).map_err(|e| e.to_string())?;
    migrate(&storage::open_database(&path).map_err(|e| e.to_string())?)?;
    let project = if let Some(project) = existing {
        project.clone()
    } else {
        let project = json!({"id":Uuid::new_v4().to_string(),"name":path.file_name().unwrap_or_default().to_string_lossy(),"path":path,"updated_at":"刚刚"});
        all.push(project.clone());
        save_registry(s, &all)?;
        project
    };
    if let Err(error) = model_settings::seed_from_project(s, &path) {
        eprintln!("项目已打开，导入模型配置失败：{error}");
    }
    Ok(project)
}
fn extract_video_frame(source: &Path, destination: &Path, last: bool) -> Result<(), String> {
    let binary = if Path::new("/opt/homebrew/bin/ffmpeg").exists() { "/opt/homebrew/bin/ffmpeg" } else { "ffmpeg" };
    let mut filter = "select=eq(n\\,0)".to_string();
    if last {
        let probe = if Path::new("/opt/homebrew/bin/ffprobe").exists() { "/opt/homebrew/bin/ffprobe" } else { "ffprobe" };
        let output = crate::background_command(probe).args(["-v", "error", "-select_streams", "v:0", "-count_frames", "-show_entries", "stream=nb_read_frames", "-of", "json"]).arg(source).output().map_err(|e|format!("读取尾帧需要 FFprobe：{e}"))?;
        if !output.status.success() { return Err("无法读取视频帧数".into()); }
        let info: Value = serde_json::from_slice(&output.stdout).map_err(|e|e.to_string())?;
        let count = info["streams"][0]["nb_read_frames"].as_str().and_then(|n|n.parse::<u64>().ok()).filter(|n|*n > 0).ok_or("视频没有可用画面")?;
        filter = format!("select=eq(n\\,{})", count - 1);
    }
    let output = crate::background_command(binary).args(["-nostdin", "-v", "error", "-y", "-i"]).arg(source).args(["-map", "0:v:0", "-vf", &filter, "-frames:v", "1", "-vsync", "0"]).arg(destination).output().map_err(|e|format!("提取画面需要 FFmpeg：{e}"))?;
    if !output.status.success() || !destination.is_file() { let _ = fs::remove_file(destination); return Err(format!("视频帧提取失败：{}", String::from_utf8_lossy(&output.stderr))); }
    Ok(())
}
fn video_frame(s: &AppState, v: &Value) -> Result<Value, String> {
    let _lock=s.guard.lock().map_err(|_|"本地数据锁不可用")?;
    let pid = project_id(v)?;
    let c = db(s, &pid)?;
    let mid = intv(v, "media_id")?;
    let sid = intv(v, "clip_id")?;
    let frame = strv(v, "frame")?;
    if frame != "first" && frame != "last" { return Err("请选择首帧或尾帧".into()); }
    let belongs: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM clip_videos WHERE clip_id=? AND media_id=?)", params![sid, mid], |r|r.get(0)).map_err(|e|e.to_string())?;
    if !belongs { return Err("该视频不属于所选片段".into()); }
    let video = media(&c, Some(mid)).ok_or("视频不存在")?;
    if video["kind"] != "video" { return Err("请选择视频素材".into()); }
    let name = format!("视频{}-{}.png", mid, if frame == "last" { "尾帧" } else { "首帧" });
    let dir = PathBuf::from(strv(&project(s, &pid)?, "path")?).join("assets/images");
    fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
    let out = dir.join(format!("{}.png", Uuid::new_v4()));
    extract_video_frame(Path::new(&strv(&video, "path")?), &out, frame == "last")?;
    if let Err(e) = c.execute("INSERT INTO media(name,path,kind,created_at) VALUES(?,?,?,?)", params![name,out.to_string_lossy(),"image",now()]) { let _ = fs::remove_file(&out); return Err(e.to_string()); }
    touch(s, &pid);
    media(&c, Some(c.last_insert_rowid())).ok_or("保存图片失败".into())
}

fn project_id(v:&Value)->Result<String,String>{strv(v,"project_id")}
fn insert_role(s:&AppState,v:&Value)->Result<Value,String>{let pid=project_id(v)?;let c=db(s,&pid)?;let name=strv(v,"name")?;let d=v.get("description").and_then(Value::as_str).unwrap_or("");let enabled=v.get("enabled").and_then(Value::as_bool).unwrap_or(true);let category=v.get("category").and_then(Value::as_str).unwrap_or("person");c.execute("INSERT INTO assets(name,description,enabled,category,created_at) VALUES(?,?,?,?,?)",params![name,d,enabled,category,now()]).map_err(|e|e.to_string())?;touch(s,&pid);Ok(json!({"id":c.last_insert_rowid(),"name":name,"description":d,"enabled":enabled,"category":category,"design_media_id":null,"images":[],"audios":[]}))}
fn update_role(s:&AppState,v:&Value)->Result<Value,String>{
    let pid=project_id(v)?;
    update_role_fields(&db(s,&pid)?,v)?;
    touch(s,&pid);
    Ok(json!({"ok":true}))
}
fn update_role_fields(c:&Connection,v:&Value)->Result<(),String>{
    c.execute("UPDATE assets SET name=?,description=?,design_media_id=?,enabled=COALESCE(?,enabled),category=COALESCE(?,category) WHERE id=?",params![strv(v,"name")?,v.get("description").and_then(Value::as_str).unwrap_or(""),opti(v,"design_media_id"),v.get("enabled").and_then(Value::as_bool),v.get("category").and_then(Value::as_str),intv(v,"id")?]).map_err(|e|e.to_string())?;
    Ok(())
}
fn delete_role(s:&AppState,v:&Value)->Result<Value,String>{let pid=project_id(v)?;db(s,&pid)?.execute("DELETE FROM assets WHERE id=?",[intv(v,"id")?]).map_err(|e|e.to_string())?;touch(s,&pid);Ok(json!({"ok":true}))}
fn migrate_role_media_names(c: &Connection) -> Result<(), String> {
    c.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
    let result = (|| -> rusqlite::Result<()> {
        let version: i64 = c.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version < 18 {
            c.execute_batch("ALTER TABLE role_media ADD COLUMN name TEXT NOT NULL DEFAULT '';
                UPDATE role_media SET name=(SELECT m.name FROM media m WHERE m.id=role_media.media_id)
                WHERE media_id IN (SELECT id FROM media WHERE deleted_at IS NULL);
                INSERT INTO role_media(role_id,media_id,name)
                SELECT a.id,m.id,m.name FROM assets a JOIN media m ON m.id=a.design_media_id
                WHERE m.deleted_at IS NULL ON CONFLICT(role_id,media_id) DO NOTHING;")?;
            for (event, suffix) in [("INSERT", "insert"), ("UPDATE OF design_media_id", "update")] {
                c.execute_batch(&format!("CREATE TRIGGER link_asset_design_media_{suffix} AFTER {event} ON assets
                    WHEN NEW.design_media_id IS NOT NULL
                    BEGIN
                        INSERT INTO role_media(role_id,media_id,name)
                        SELECT NEW.id,id,name FROM media WHERE id=NEW.design_media_id
                        ON CONFLICT(role_id,media_id) DO NOTHING;
                    END;"))?;
            }
            c.execute_batch("PRAGMA user_version=18;")?;
        }
        c.execute_batch("COMMIT")
    })();
    if result.is_err() { let _ = c.execute_batch("ROLLBACK"); }
    result.map_err(|e| e.to_string())
}

fn migrate_asset_media_table(c: &Connection) -> Result<(), String> {
    c.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
    let result = (|| {
        let version: i64 = c.query_row("PRAGMA user_version", [], |row| row.get(0)).map_err(|e| e.to_string())?;
        if version < 19 {
            c.execute_batch("ALTER TABLE role_media RENAME TO asset_media;
                ALTER TABLE asset_media RENAME COLUMN role_id TO asset_id;
                DROP TRIGGER IF EXISTS revision_role_media_INSERT;
                DROP TRIGGER IF EXISTS revision_role_media_UPDATE;
                DROP TRIGGER IF EXISTS revision_role_media_DELETE;
                DROP TRIGGER IF EXISTS active_role_media_media_id_INSERT;
                DROP TRIGGER IF EXISTS active_role_media_media_id_UPDATE;").map_err(|e| e.to_string())?;
            catalog::install(c)?;
            c.execute_batch("PRAGMA user_version=19;").map_err(|e| e.to_string())?;
        }
        c.execute_batch("COMMIT").map_err(|e| e.to_string())
    })();
    if result.is_err() { let _ = c.execute_batch("ROLLBACK"); }
    result
}

fn asset_images(c: &Connection, asset_id: i64, design: Option<i64>) -> Result<Vec<Value>, String> {
    let mut query = c.prepare("SELECT m.id,COALESCE(NULLIF(am.name,''),m.name),m.path,m.kind,m.created_at
        FROM media m LEFT JOIN asset_media am ON am.media_id=m.id AND am.asset_id=?1
        WHERE m.deleted_at IS NULL AND (am.media_id IS NOT NULL OR m.id=?2)
        ORDER BY CASE WHEN m.id=?2 THEN 0 ELSE 1 END,m.id DESC").map_err(|e| e.to_string())?;
    let images = query.query_map(params![asset_id, design], |row| Ok(json!({
        "id": row.get::<_,i64>(0)?, "name": row.get::<_,String>(1)?, "path": row.get::<_,String>(2)?,
        "kind": row.get::<_,String>(3)?, "created_at": row.get::<_,String>(4)?
    }))).map_err(|e| e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e| e.to_string())?;
    Ok(images)
}

fn link_asset_media(c: &Connection, asset_id: i64, media_id: i64, name: Option<&str>) -> Result<(), String> {
    let exists = c.query_row("SELECT EXISTS(SELECT 1 FROM assets WHERE id=?)", [asset_id], |r| r.get::<_, bool>(0)).map_err(|e| e.to_string())?;
    if !exists { return Err("资产不存在".into()); }
    let kind = c.query_row("SELECT kind FROM media WHERE id=? AND deleted_at IS NULL", [media_id], |r| r.get::<_, String>(0)).optional().map_err(|e| e.to_string())?;
    match kind.as_deref() {
        Some("image") => {},
        Some(_) => return Err("资产参考图必须是图片".into()),
        None => return Err("素材不存在".into()),
    }
    c.execute("INSERT INTO asset_media(asset_id,media_id,name) SELECT ?1,id,COALESCE(?3,name) FROM media WHERE id=?2
        ON CONFLICT(asset_id,media_id) DO UPDATE SET name=excluded.name WHERE ?3 IS NOT NULL",
        params![asset_id, media_id, name]).map_err(|e| e.to_string())?;
    Ok(())
}
fn add_asset_media(s: &AppState, v: &Value) -> Result<Value, String> {
    let pid = project_id(v)?;
    let name = v.get("name").map(|_| strv(v, "name")).transpose()?;
    if name.as_ref().is_some_and(|name| name.trim().is_empty()) {
        return Err("请输入资产图片名称".into());
    }
    let mut c = db(s, &pid)?;
    let tx = c.transaction().map_err(|e| e.to_string())?;
    link_asset_media(&tx, intv(v, "asset_id")?, intv(v, "media_id")?, name.as_deref().map(str::trim))?;
    tx.commit().map_err(|e| e.to_string())?;
    touch(s, &pid);
    Ok(json!({"ok": true}))
}

fn rename_asset_media(s: &AppState, v: &Value) -> Result<Value, String> {
    let pid = project_id(v)?;
    let name = strv(v, "name")?;
    if name.trim().is_empty() { return Err("请输入资产图片名称".into()); }
    let changed = db(s, &pid)?.execute("UPDATE asset_media SET name=? WHERE asset_id=? AND media_id=?
        AND EXISTS(SELECT 1 FROM media WHERE id=asset_media.media_id AND deleted_at IS NULL)",
        params![name.trim(), intv(v, "asset_id")?, intv(v, "media_id")?]).map_err(|e| e.to_string())?;
    if changed == 0 { return Err("资产图片不存在".into()); }
    touch(s, &pid);
    Ok(json!({"ok": true}))
}
fn role_audios(c:&Connection, role_id:i64)->Result<Vec<Value>,String>{
 let mut q=c.prepare("SELECT m.id,a.name,m.path,m.kind,m.created_at FROM role_audio a JOIN media m ON m.id=a.media_id WHERE a.role_id=? AND m.deleted_at IS NULL ORDER BY m.id DESC").map_err(|e|e.to_string())?;
 let result=q.query_map([role_id],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"path":r.get::<_,String>(2)?,"kind":r.get::<_,String>(3)?,"created_at":r.get::<_,String>(4)?}))).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string());result
}
fn manage_role_audio(s:&AppState,v:&Value,delete:bool)->Result<Value,String>{
 let pid=project_id(v)?;let c=db(s,&pid)?;let rid=intv(v,"asset_id")?;let mid=intv(v,"media_id")?;
 if delete {c.execute("DELETE FROM role_audio WHERE role_id=? AND media_id=?",params![rid,mid]).map_err(|e|e.to_string())?;}
 else {let name=strv(v,"name")?;if name.trim().is_empty(){return Err("请输入音频名称".into())}
 let category=c.query_row("SELECT category FROM assets WHERE id=?",[rid],|r|r.get::<_,String>(0)).optional().map_err(|e|e.to_string())?.ok_or("资产不存在")?;
 if !matches!(category.as_str(),"person"|"creature"){return Err("仅人物和生物资产支持音频参考".into())}
 if media(&c,Some(mid)).map(|m|m["kind"]!="audio").unwrap_or(true){return Err("请选择有效的音频素材".into())}
 c.execute("INSERT INTO role_audio(role_id,media_id,name) VALUES(?,?,?) ON CONFLICT(role_id,media_id) DO UPDATE SET name=excluded.name",params![rid,mid,name.trim()]).map_err(|e|e.to_string())?;}
 touch(s,&pid);Ok(json!({"ok":true}))
}
fn delete_asset_media(s:&AppState,v:&Value)->Result<Value,String>{let pid=project_id(v)?;let asset_id=intv(v,"asset_id")?;let media_id=intv(v,"media_id")?;let mut c=db(s,&pid)?;let tx=c.transaction().map_err(|e|e.to_string())?;tx.execute("DELETE FROM asset_media WHERE asset_id=? AND media_id=?",params![asset_id,media_id]).map_err(|e|e.to_string())?;tx.execute("UPDATE assets SET design_media_id=NULL WHERE id=? AND design_media_id=?",params![asset_id,media_id]).map_err(|e|e.to_string())?;tx.commit().map_err(|e|e.to_string())?;touch(s,&pid);Ok(json!({"ok":true}))}
fn insert_episode(s:&AppState,v:&Value)->Result<Value,String>{let pid=project_id(v)?;let c=db(s,&pid)?;let n:i64=c.query_row("SELECT COUNT(*) FROM episodes",[],|r|r.get(0)).map_err(|e|e.to_string())?;let title=strv(v,"title")?;let d=v.get("description").and_then(Value::as_str).unwrap_or("");c.execute("INSERT INTO episodes(title,description,sort_order,created_at,storyboard) VALUES(?,?,?,?,?)",params![title,d,n,now(),v.get("storyboard").unwrap_or(&Value::Null).to_string()]).map_err(|e|e.to_string())?;touch(s,&pid);Ok(json!({"id":c.last_insert_rowid(),"title":title,"description":d}))}
fn update_episode(s:&AppState,v:&Value)->Result<Value,String>{
    let pid=project_id(v)?;
    let mut c=db(s,&pid)?;
    let tx=c.transaction().map_err(|e|e.to_string())?;
    update_episode_fields(&tx,v)?;
    tx.commit().map_err(|e|e.to_string())?;
    touch(s,&pid);
    Ok(json!({"ok":true}))
}
fn update_episode_fields(c:&Connection,v:&Value)->Result<(),String>{
    let id=intv(v,"id")?;
    let final_video = v.get("final_video_media_id");
    let final_video_id = match final_video {
        None | Some(Value::Null) => None,
        Some(video) => {
            let mid = video.as_i64().ok_or("成片素材 ID 无效")?;
            let item = media(c, Some(mid)).ok_or("成片素材不存在或已删除")?;
            if item["kind"] != "video" { return Err("成片必须是视频素材".into()); }
            Some(mid)
        }
    };
    if c.execute("UPDATE episodes SET title=?,description=?,cover_media_id=?,
            final_video_media_id=CASE WHEN ? THEN ? ELSE final_video_media_id END WHERE id=?",
        params![strv(v,"title")?,v.get("description").and_then(Value::as_str).unwrap_or(""),opti(v,"cover_media_id"),
            final_video.is_some(),final_video_id,id])
        .map_err(|e|e.to_string())?!=1 {return Err("剧集不存在".into())}
    if let Some(board)=v.get("storyboard") {
        c.execute("UPDATE episodes SET storyboard=? WHERE id=?",params![board.to_string(),id]).map_err(|e|e.to_string())?;
    }
    Ok(())
}

fn delete_episode(s:&AppState,v:&Value)->Result<Value,String>{let pid=project_id(v)?;db(s,&pid)?.execute("DELETE FROM episodes WHERE id=?",[intv(v,"id")?]).map_err(|e|e.to_string())?;touch(s,&pid);Ok(json!({"ok":true}))}
fn insert_clip(s:&AppState,v:&Value)->Result<Value,String>{
    let pid=project_id(v)?;
    let mut c=db(s,&pid)?;
    let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e|e.to_string())?;
    let ep=intv(v,"episode_id")?;
    let title=strv(v,"title")?;
    let order=scenes::clip_order(&tx,ep)?;
    let anchor=v.get("anchor_clip_id").map(|id| {
        let id=id.as_i64().ok_or("片段 ID 无效")?;
        let index=order.iter().position(|(clip,_)|*clip==id).ok_or("指定片段不存在于当前剧集")?;
        let after=match v["position"].as_str(){Some("before")=>false,Some("after")=>true,_=>return Err("插入位置无效")};
        Ok::<_,&str>((index+usize::from(after),order[index].1))
    }).transpose()?;
    if anchor.is_none() && v.get("position").is_some(){return Err("缺少目标片段".into());}
    let parent=match opti(v,"scene_id").or(anchor.map(|(_,scene)|scene)) {
        Some(id)=>id,
        None=>scenes::insert_parent(&tx,ep,&title)?,
    };
    let position=anchor.map(|(index,_)|index).unwrap_or_else(||order.iter().rposition(|(_,id)|*id==parent).map(|i|i+1).unwrap_or(order.len()));
    let id=scenes::next_clip_id(&tx)?;
    tx.execute("INSERT INTO clips(id,episode_id,scene_id,title,description,prompt,sort_order,created_at,creation_mode,first_media_id,last_media_id,reference_media_id)
        VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",params![id,ep,parent,title,v["description"].as_str().unwrap_or(""),
        v["prompt"].as_str().unwrap_or(""),position as i64,now(),v["creation_mode"].as_str().unwrap_or("default"),
        opti(v,"first_media_id"),opti(v,"last_media_id"),opti(v,"reference_media_id")]).map_err(|e|e.to_string())?;
    if let Some(options)=v.get("generation_options") {
        tx.execute("INSERT INTO clip_options VALUES(?,?)",params![id,options.to_string()]).map_err(|e|e.to_string())?;
    }
    let mut ids:Vec<_>=order.into_iter().map(|(id,_)|id).collect();
    ids.insert(position,id);
    scenes::set_clip_order(&tx,ep,&ids)?;
    tx.commit().map_err(|e|e.to_string())?;
    touch(s,&pid);
    rest::get_clip(&c,id)
}
fn duplicate_clip(s:&AppState,v:&Value)->Result<Value,String>{
    let pid=project_id(v)?;
    let mut c=db(s,&pid)?;
    let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e|e.to_string())?;
    let source=intv(v,"id")?;
    let (ep,parent):(i64,i64)=tx.query_row("SELECT episode_id,scene_id FROM clips WHERE id=?",[source],|r|Ok((r.get(0)?,r.get(1)?)))
        .optional().map_err(|e|e.to_string())?.ok_or("片段不存在")?;
    let order=scenes::clip_order(&tx,ep)?;
    let position=match v.get("position").and_then(Value::as_str) {
        None=>order.iter().rposition(|(_,scene)|*scene==parent).unwrap()+1,
        Some(position @ ("before"|"after"))=>order.iter().position(|(clip,_)|*clip==source).unwrap()+usize::from(position=="after"),
        _=>return Err("插入位置无效".into()),
    };
    let id=copy_clip_content(&tx,source,parent,position,"（副本）")?;
    let mut ids:Vec<_>=order.into_iter().map(|(id,_)|id).collect();
    ids.insert(position,id);
    scenes::set_clip_order(&tx,ep,&ids)?;
    tx.commit().map_err(|e|e.to_string())?;
    touch(s,&pid);
    Ok(json!({"id":id,"episode_id":ep,"scene_id":parent}))
}
fn copy_clip_content(c: &Connection, source: i64, parent: i64, position: usize, title_suffix: &str) -> Result<i64,String> {
    let id=scenes::next_clip_id(c)?;
    c.execute("INSERT INTO clips(id,episode_id,scene_id,title,description,prompt,sort_order,created_at,first_media_id,last_media_id,reference_media_id,creation_mode)
        SELECT ?,episode_id,?,title || ?,description,prompt,?,?,first_media_id,last_media_id,reference_media_id,creation_mode FROM clips WHERE id=?",
        params![id,parent,title_suffix,position as i64,now(),source]).map_err(|e|e.to_string())?;
    for table in ["clip_options","clip_scripts"] {
        c.execute(&format!("INSERT INTO {table}(clip_id,value) SELECT ?,value FROM {table} WHERE clip_id=?"),params![id,source]).map_err(|e|e.to_string())?;
    }
    c.execute("INSERT INTO clip_canvases SELECT ?,draft,1 FROM clip_canvases WHERE clip_id=?",params![id,source]).map_err(|e|e.to_string())?;
    c.execute("INSERT INTO clip_canvas_sources SELECT ?,media_id FROM clip_canvas_sources WHERE clip_id=?",params![id,source]).map_err(|e|e.to_string())?;
    Ok(id)
}
fn update_clip(s:&AppState,v:&Value)->Result<Value,String>{
    let pid=project_id(v)?;
    let mut c=db(s,&pid)?;
    let tx=c.transaction().map_err(|e|e.to_string())?;
    update_clip_fields(&tx,v)?;
    tx.commit().map_err(|e|e.to_string())?;
    touch(s,&pid);
    Ok(json!({"ok":true}))
}
fn update_clip_fields(c:&Connection,v:&Value)->Result<(),String>{
    let id=intv(v,"id")?;
    if c.execute("UPDATE clips SET title=?,description=?,prompt=COALESCE(?,prompt),first_media_id=?,last_media_id=?,reference_media_id=? WHERE id=?",
        params![strv(v,"title")?,strv(v,"description")?,v.get("prompt").and_then(Value::as_str),opti(v,"first_media_id"),opti(v,"last_media_id"),opti(v,"reference_media_id"),id])
        .map_err(|e|e.to_string())?!=1 {return Err("片段不存在".into())}
    if let Some(options)=v.get("generation_options") {
        c.execute("INSERT INTO clip_options VALUES(?,?) ON CONFLICT(clip_id) DO UPDATE SET value=excluded.value",params![id,options.to_string()]).map_err(|e|e.to_string())?;
    }
    Ok(())
}
fn reorder_clips(s:&AppState,v:&Value)->Result<Value,String>{
    let pid=project_id(v)?;
    let mut c=db(s,&pid)?;
    let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e|e.to_string())?;
    let ids=v["clip_ids"].as_array().ok_or("缺少片段顺序")?.iter()
        .map(|id|id.as_i64().ok_or("片段 ID 无效")).collect::<Result<Vec<_>,_>>()?;
    scenes::set_clip_order(&tx,intv(v,"episode_id")?,&ids)?;
    tx.commit().map_err(|e|e.to_string())?;
    touch(s,&pid);
    Ok(json!({"ok":true}))
}
fn reorder_episodes(s:&AppState,v:&Value)->Result<Value,String>{let pid=project_id(v)?;let mut c=db(s,&pid)?;let tx=c.transaction().map_err(|e|e.to_string())?;let ids=v["episode_ids"].as_array().ok_or("缺少剧集顺序")?;let count:i64=tx.query_row("SELECT COUNT(*) FROM episodes",[],|r|r.get(0)).map_err(|e|e.to_string())?;let mut seen=std::collections::HashSet::new();if ids.len()!=count as usize{return Err("请提交完整剧集顺序".into())}for (i,id) in ids.iter().enumerate(){let id=id.as_i64().ok_or("剧集 ID 无效")?;if !seen.insert(id)||tx.execute("UPDATE episodes SET sort_order=? WHERE id=?",params![i as i64,id]).map_err(|e|e.to_string())?!=1{return Err("剧集顺序无效".into())}}tx.commit().map_err(|e|e.to_string())?;touch(s,&pid);Ok(json!({"ok":true}))}
fn select_clip_video(s:&AppState,v:&Value)->Result<Value,String>{
 let mut c=db(s,&project_id(v)?)?; let tx=c.transaction().map_err(|e|e.to_string())?;
 let id=intv(v,"clip_id")?;let mid=intv(v,"media_id")?;
 select_clip_asset_video(&tx,id,mid)?;
 tx.commit().map_err(|e|e.to_string())?;Ok(json!({"ok":true}))
}
fn select_clip_asset_video(tx:&Connection,id:i64,mid:i64)->Result<(),String>{
 if media(&tx,Some(mid)).map(|m|m["kind"]!="video").unwrap_or(true){return Err("请选择有效的视频素材".into())}
 tx.execute("INSERT OR IGNORE INTO clip_videos(clip_id,media_id) VALUES(?,?)",params![id,mid]).map_err(|e|e.to_string())?;
 if tx.execute("UPDATE clips SET video_media_id=? WHERE id=?",params![mid,id]).map_err(|e|e.to_string())?!=1{return Err("片段不存在".into())}
 Ok(())
}
fn merge_video_files(paths:&[String],out:&Path,width:i64,height:i64)->Result<(),String>{
 if width<64||height<64||width>8192||height>8192||width%2!=0||height%2!=0{return Err("合并尺寸必须为64–8192范围内的偶数".into())}
 if paths.is_empty(){return Err("没有可合并的视频".into())}
 let binary=if Path::new("/opt/homebrew/bin/ffmpeg").exists(){"/opt/homebrew/bin/ffmpeg"}else{"ffmpeg"};
 let probe=if Path::new("/opt/homebrew/bin/ffprobe").exists(){"/opt/homebrew/bin/ffprobe"}else{"ffprobe"};
 let mut cmd=crate::background_command(binary);cmd.args(["-nostdin","-v","error"]);
 let mut metadata=Vec::new();
 for path in paths{let output=crate::background_command(probe).args(["-v","error","-show_streams","-show_format","-of","json",path]).output().map_err(|e|format!("读取视频需要 FFprobe：{e}"))?;if !output.status.success(){return Err(format!("无法读取视频：{path}"))}let info:Value=serde_json::from_slice(&output.stdout).map_err(|e|e.to_string())?;let duration=info["format"]["duration"].as_str().and_then(|v|v.parse::<f64>().ok()).filter(|v|v.is_finite()&&*v>0.0).ok_or("无法读取视频时长")?;let audio=info["streams"].as_array().map(|xs|xs.iter().any(|x|x["codec_type"]=="audio")).unwrap_or(false);metadata.push((duration,audio));cmd.arg("-i").arg(path);}
 let mut filters=Vec::new();for (i,(duration,audio)) in metadata.iter().enumerate(){filters.push(format!("[{i}:v]scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps=24,setpts=PTS-STARTPTS[v{i}]"));filters.push(if *audio{format!("[{i}:a]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,apad,atrim=duration={duration},asetpts=PTS-STARTPTS[a{i}]")}else{format!("anullsrc=r=48000:cl=stereo,atrim=duration={duration},asetpts=PTS-STARTPTS[a{i}]")});}
 filters.push(format!("{}concat=n={}:v=1:a=1[outv][outa]",(0..paths.len()).map(|i|format!("[v{i}][a{i}]")).collect::<String>(),paths.len()));
 let result=cmd.args(["-filter_complex",&filters.join(";"),"-map","[outv]","-map","[outa]","-c:v","libx264","-preset","fast","-c:a","aac","-pix_fmt","yuv420p","-movflags","+faststart"]).arg(out).output().map_err(|e|format!("合并需要 FFmpeg：{e}"))?;
 if !result.status.success(){let _=fs::remove_file(out);return Err(format!("视频合并失败：{}",String::from_utf8_lossy(&result.stderr)))}Ok(())
}
fn merge_episode(s: &AppState, v: &Value) -> Result<Value, String> {
 let pid = project_id(v)?;
 let c = db(s, &pid)?;
 let episode = intv(v, "episode_id")?;
 let units = scenes::episode_playback_units(&c, episode)?;
 if units.is_empty() { return Err("剧集没有可合并的片段".into()); }
 let paths = units.iter().map(|unit| {
   unit["video_media"]["path"].as_str().map(str::to_string)
     .ok_or_else(|| format!("请为「{}」选择视频后合并", unit["title"].as_str().unwrap_or("未命名")))
 }).collect::<Result<Vec<_>, _>>()?;
 let root = PathBuf::from(strv(&project(s, &pid)?, "path")?);
 let dir = root.join("assets/videos");
 fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
 let out = dir.join(format!("episode-{episode}-{}.mp4", Uuid::new_v4()));
 merge_video_files(&paths, &out, v["width"].as_i64().unwrap_or(1280), v["height"].as_i64().unwrap_or(720))?;
 let name = format!("剧集{episode}-合并.mp4");
 c.execute("INSERT INTO media(name,path,kind,created_at) VALUES(?,?,'video',?)", params![name, out.to_string_lossy(), now()])
   .map_err(|e| e.to_string())?;
 media(&c, Some(c.last_insert_rowid())).ok_or("合并视频入库失败".into())
}
fn insert_prompt(s:&AppState,v:&Value)->Result<Value,String>{let pid=project_id(v)?;let c=db(s,&pid)?;let name=strv(v,"name")?;let content=v.get("content").and_then(Value::as_str).unwrap_or("");let cat=v.get("category").and_then(Value::as_str).unwrap_or("通用");let t=now();c.execute("INSERT INTO prompts(name,content,category,created_at,updated_at) VALUES(?,?,?,?,?)",params![name,content,cat,t,t]).map_err(|e|e.to_string())?;touch(s,&pid);Ok(json!({"id":c.last_insert_rowid(),"name":name,"content":content,"category":cat}))}
fn update_prompt(s:&AppState,v:&Value)->Result<Value,String>{
    let pid=project_id(v)?;
    update_prompt_fields(&db(s,&pid)?,v)?;
    touch(s,&pid);
    Ok(json!({"ok":true}))
}
fn update_prompt_fields(c:&Connection,v:&Value)->Result<(),String>{
    c.execute("UPDATE prompts SET name=?,content=?,category=?,updated_at=? WHERE id=?",params![strv(v,"name")?,v.get("content").and_then(Value::as_str).unwrap_or(""),v.get("category").and_then(Value::as_str).unwrap_or("通用"),now(),intv(v,"id")?]).map_err(|e|e.to_string())?;
    Ok(())
}
fn save_settings(s:&AppState,v:&Value)->Result<Value,String>{
 if v.get("project_id").is_some(){project(s,&project_id(v)?)?;}
 model_settings::save(s,v.get("settings").ok_or("缺少工作室模型配置")?)?;
 Ok(json!({"ok":true}))
}
const LLM_CONNECT_TIMEOUT_SECONDS: u64 = 15;

fn llm_request_error(
    error: &reqwest::Error,
    endpoint: &str,
    context: &str,
    timeout_secs: Option<u64>,
    phase: &str,
) -> String {
    let operation = if context == "structured" { "分镜模型请求" } else { "Prompt 优化请求" };
    let reason = match (error.is_connect(), error.is_timeout()) {
        (true, true) => format!("连接模型服务超时（最多等待 {LLM_CONNECT_TIMEOUT_SECONDS} 秒），请检查网络及服务状态"),
        (true, false) => "连接模型服务失败，请检查服务是否运行及接口地址".into(),
        (false, true) => {
            let limit = timeout_secs.map(|seconds| format!("（最多等待 {seconds} 秒）")).unwrap_or_default();
            format!("{phase}超时{limit}，请检查网络及模型服务日志")
        }
        (false, false) => "模型连接中断或请求发送失败，请检查模型服务日志".into(),
    };
    let mut details = vec![error.to_string()];
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        details.push(cause.to_string());
        source = cause.source();
    }
    format!("{operation}失败：{reason}。接口：{endpoint}；详情：{}", details.join(" → "))
}

fn request_llm_completion(
    request: reqwest::blocking::RequestBuilder,
    endpoint: &str,
    context: &str,
    timeout_secs: Option<u64>,
) -> Result<Value, String> {
    let response = request.send().map_err(|error| {
        llm_request_error(&error, endpoint, context, timeout_secs, "发送请求或等待模型响应")
    })?;
    let status = response.status();
    let body: Value = response.json().map_err(|error| {
        if error.is_timeout() {
            llm_request_error(&error, endpoint, context, timeout_secs, "读取模型响应")
        } else {
            format!("无法解析 LLM 响应：{error}")
        }
    })?;
    if !status.is_success() {
        return Err(format!("LLM 服务返回 {status}：{body}"));
    }
    Ok(body)
}

fn optimize_prompt(s:&AppState,v:&Value)->Result<Value,String>{let pid=project_id(v)?;let prompt=strv(v,"prompt")?;if prompt.trim().is_empty(){return Err("请先输入 Prompt".into())}let c=db(s,&pid)?;let settings=model_settings::load(s)?;let selected=generation_channels::resolve(&settings,v,"llm","chat")?;let model=&selected;let base=model["base_url"].as_str().filter(|x|!x.trim().is_empty()).or_else(||model["url"].as_str().filter(|x|!x.trim().is_empty())).unwrap_or("").trim_end_matches('/');if base.is_empty(){return Err("请先在统一渠道配置中添加 LLM 渠道".into())}let endpoint=if base.ends_with("/chat/completions"){base.to_string()}else{format!("{}/chat/completions",base)};let model_name=model["model"].as_str().filter(|x|!x.trim().is_empty()).unwrap_or("gpt-4o-mini");let context=v.get("kind").and_then(Value::as_str).unwrap_or("image");let default_instruction=if context=="video"{"结合用户提供的参考图片，优化为清晰、连贯、可用于 AI 视频生成的中文 Prompt。描述参考图中的主体、环境与视觉风格，并保留原意，强化主体动作、镜头运动和场景变化。保留所有 @ 引用标记及其名称不变。只返回优化后的 Prompt，不要解释。"}else{"结合用户提供的参考图片，优化为具体、可用于 AI 图片生成的中文 Prompt。描述参考图中的主体、构图、色彩与视觉风格，并保留原意，强化光线、材质和画面细节。保留所有 @ 引用标记及其名称不变。只返回优化后的 Prompt，不要解释。"};let custom_instruction=v.get("instruction").and_then(Value::as_str).unwrap_or("").trim();let h3=v["prompt_format"]=="minimax-h3";let instruction=if h3{h3_prompt::instruction(&c,v)?}else if v["prompt_format"]=="wan3.0"{wan_prompt::instruction(v)}else if context=="structured"{custom_instruction.to_string()}else if custom_instruction.is_empty(){default_instruction.to_string()}else{format!("{default_instruction}\n用户的额外优化要求：{custom_instruction}")};let mut content=vec![json!({"type":"text","text":prompt})];if let Some(ids)=v.get("image_media_ids").and_then(Value::as_array){for id in ids.iter().filter_map(Value::as_i64){let item=media(&c,Some(id)).ok_or("参考图片不存在")?;if item["kind"]!="image"{return Err("Prompt 优化参考图必须是图片".into())}let path=item["path"].as_str().ok_or("参考图片路径无效")?;let raster=svg::reference_path(Path::new(path))?;let path=raster.to_str().ok_or("参考图片路径无效")?;let bytes=fs::read(path).map_err(|e|format!("读取参考图片失败：{e}"))?;let mime=match Path::new(path).extension().and_then(|x|x.to_str()).unwrap_or("").to_ascii_lowercase().as_str(){"jpg"|"jpeg"=>"image/jpeg","webp"=>"image/webp","gif"=>"image/gif",_=>"image/png"};let encoded=base64::engine::general_purpose::STANDARD.encode(bytes);content.push(json!({"type":"image_url","image_url":{"url":format!("data:{mime};base64,{encoded}")}}));}}
    let timeout_secs = if context == "structured" || h3 { None } else { Some(90) };
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(LLM_CONNECT_TIMEOUT_SECONDS))
        .timeout(timeout_secs.map(std::time::Duration::from_secs))
        .build()
        .map_err(|e| e.to_string())?;
    let user_content = if content.len() == 1 { json!(prompt) } else { json!(content) };
    let mut request = client.post(&endpoint).json(&json!({
        "model": model_name,
        "messages": [
            {"role": "system", "content": instruction},
            {"role": "user", "content": user_content},
        ],
    }));
    if let Some(key) = model["api_key"].as_str().filter(|x| !x.is_empty()) {
        request = request.bearer_auth(key);
    }
    let body = request_llm_completion(request, &endpoint, context, timeout_secs)?;
    let result = body.pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .ok_or("LLM 未返回优化后的 Prompt")?;
    if h3 {
        h3_prompt::validate(result, v["h3_mode"].as_str().unwrap_or(""))?;
    }
    Ok(json!({"prompt": result}))
}

#[cfg(test)]
mod llm_request_tests {
    use super::*;
    use std::{io::{Read, Write}, net::TcpListener, sync::mpsc, time::Duration};

    #[test]
    fn llm_timeouts_identify_the_failed_request_phase() {
        for (scheme, response, expected) in [
            ("https", "", "连接模型服务超时（最多等待 15 秒）"),
            ("http", "", "发送请求或等待模型响应超时（最多等待 1 秒）"),
            ("http", "HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n{", "读取模型响应超时（最多等待 1 秒）"),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let endpoint = format!("{scheme}://{}/v1/chat/completions", listener.local_addr().unwrap());
            let (release, finished) = mpsc::channel();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                assert!(stream.read(&mut [0; 4096]).unwrap() > 0);
                stream.write_all(response.as_bytes()).unwrap();
                let _ = finished.recv_timeout(Duration::from_secs(3));
            });
            let client = reqwest::blocking::Client::builder()
                .no_proxy()
                .connect_timeout(Duration::from_millis(500))
                .timeout(Duration::from_secs(1))
                .build()
                .unwrap();
            let result = request_llm_completion(client.post(&endpoint), &endpoint, "image", Some(1));
            let _ = release.send(());
            server.join().unwrap();
            let error = result.unwrap_err();
            assert!(error.contains(expected), "unexpected diagnostic: {error}");
        }
    }
}

fn import_pose_reference(s:&AppState,v:&Value)->Result<Value,String>{
 let pid=project_id(v)?;
 let encoded=strv(v,"data_url")?;
 let encoded=encoded.strip_prefix("data:image/png;base64,").ok_or("姿势截图必须是 PNG 图片")?;
 if encoded.len()>24*1024*1024{return Err("姿势截图过大".into())}
 let bytes=base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|e|format!("截图解码失败：{e}"))?;
 if !bytes.starts_with(b"\x89PNG\r\n\x1a\n"){return Err("截图 PNG 格式无效".into())}
 let root=PathBuf::from(project(s,&pid)?["path"].as_str().ok_or("无效项目路径")?);
 let c=db(s,&pid)?;
 let dir=root.join("assets").join("images");fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
 let out=dir.join(format!("{}.png",Uuid::new_v4()));
 fs::write(&out,bytes).map_err(|e|e.to_string())?;
 let name=format!("3D姿势参考-{}.png",now());let created=now();
 if let Err(e)=c.execute("INSERT INTO media(name,path,kind,created_at) VALUES(?,?,?,?)",params![name,out.to_string_lossy(),"image",created]){let _=fs::remove_file(&out);return Err(e.to_string())}
 let id=c.last_insert_rowid();touch(s,&pid);
 Ok(json!({"id":id,"name":name,"path":out,"kind":"image","created_at":created}))
}
fn import_media(s:&AppState,v:&Value)->Result<Value,String>{
    import_media_with_name(s,v,None)
}
fn import_media_with_name(s:&AppState,v:&Value,display_name:Option<&str>)->Result<Value,String>{let pid=project_id(v)?;let source=PathBuf::from(strv(v,"source_path")?);if !source.is_file(){return Err("导入文件不存在".into())}let ext=source.extension().and_then(|x|x.to_str()).unwrap_or("png");let ext=ext.to_ascii_lowercase();let kind=match ext.as_str(){"mp4"|"mov"|"webm"|"mkv"=>"video","png"|"jpg"|"jpeg"|"webp"|"gif"|"svg"=>"image","mp3"|"wav"|"m4a"|"aac"|"ogg"|"flac"=>"audio",_=>return Err("不支持的素材格式".into())};if ext=="svg"{svg::validate(&fs::read(&source).map_err(|e|e.to_string())?)?;}if kind!="image"&&opti(v,"asset_id").is_some(){return Err("资产参考图必须是图片".into())}let root=PathBuf::from(project(s,&pid)?["path"].as_str().ok_or("无效项目路径")?);let dir=root.join("assets").join(match kind{"video"=>"videos","audio"=>"audios",_=>"images"});fs::create_dir_all(&dir).map_err(|e|e.to_string())?;let out=dir.join(format!("{}.{}",Uuid::new_v4(),ext));fs::copy(&source,&out).map_err(|e|e.to_string())?;let c=db(s,&pid)?;let name=display_name.map(str::to_owned).unwrap_or_else(||source.file_name().unwrap_or_default().to_string_lossy().into_owned());c.execute("INSERT INTO media(name,path,kind,created_at) VALUES(?,?,?,?)",params![name,out.to_string_lossy(),kind,now()]).map_err(|e|e.to_string())?;let id=c.last_insert_rowid();if let Some(role)=opti(v,"asset_id"){link_asset_media(&c,role,id,None)?;}touch(s,&pid);Ok(json!({"id":id,"name":name,"path":out,"kind":kind,"created_at":now()}))}
fn export_media(s:&AppState,v:&Value)->Result<Value,String>{let pid=project_id(v)?;let media_id=opti(v,"media_id").ok_or("缺少媒体 ID")?;let destination=PathBuf::from(strv(v,"destination_path")?);let c=db(s,&pid)?;let source:String=c.query_row("SELECT path FROM media WHERE id=? AND purged_at IS NULL",params![media_id],|r|r.get(0)).map_err(|_|"媒体不存在".to_string())?;if !Path::new(&source).is_file(){return Err("媒体文件不存在".into())}fs::copy(source,&destination).map_err(|e|format!("保存媒体失败：{e}"))?;Ok(json!({"path":destination}))}
#[allow(dead_code)]
fn legacy_generate_image(s:&AppState,v:&Value)->Result<Value,String>{
 let pid=project_id(v)?;let prompt=strv(v,"prompt")?;if prompt.trim().is_empty(){return Err("请输入画面描述".into())}let c=db(s,&pid)?;let settings=model_settings::load(s)?;let model=&settings["t2i"];let url=model["url"].as_str().unwrap_or("");if url.is_empty(){return Err("请先配置 t2i 服务地址".into())}let body=json!({"prompt":prompt,"aspect_ratio":v.get("aspect_ratio").and_then(Value::as_str).unwrap_or("16:9")});let client=reqwest::blocking::Client::builder().connect_timeout(std::time::Duration::from_secs(15)).timeout(None).build().map_err(|e|e.to_string())?;let mut req=client.post(url).json(&body);if let Some(key)=model["api_key"].as_str().filter(|x|!x.is_empty()){req=req.bearer_auth(key)}let response=req.send().map_err(|e|format!("图片生成请求失败：{e}"))?;let status=response.status();let content_type=response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|x|x.to_str().ok()).unwrap_or("").to_string();let bytes=response.bytes().map_err(|e|e.to_string())?;if !status.is_success(){return Err(format!("生成服务返回 {}：{}",status,String::from_utf8_lossy(&bytes)))}let (image,ext)=if bytes.starts_with(b"{"){let result:Value=serde_json::from_slice(&bytes).map_err(|e|format!("无法解析生成结果：{e}"))?;if let Some(encoded)=result.pointer("/data/0/b64_json").or_else(||result.pointer("/data/0/base64")).or_else(||result.get("b64_json")).or_else(||result.get("base64")).and_then(Value::as_str){(base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|e|format!("图片数据解码失败：{e}"))?,"png".to_string())}else if let Some(remote)=result.pointer("/data/0/url").or_else(||result.get("url")).and_then(Value::as_str){let ext=Path::new(remote).extension().and_then(|x|x.to_str()).unwrap_or("png").to_string();let downloaded=client.get(remote).send().and_then(|r|r.error_for_status()).and_then(|r|r.bytes()).map_err(|e|format!("下载生成图片失败：{e}"))?;(downloaded.to_vec(),ext)}else{return Err("生成服务未返回图片 URL 或 base64 数据".into())}}else{(bytes.to_vec(),if content_type.contains("jpeg"){"jpg".into()}else if content_type.contains("webp"){"webp".into()}else{"png".into()})};let root=PathBuf::from(project(s,&pid)?["path"].as_str().ok_or("无效项目路径")?);let dir=root.join("assets").join("images");fs::create_dir_all(&dir).map_err(|e|e.to_string())?;let out=dir.join(format!("{}.{}",Uuid::new_v4(),ext));fs::write(&out,image).map_err(|e|e.to_string())?;let name=format!("t2i-{}.{}",now(),ext);c.execute("INSERT INTO media(name,path,kind,created_at) VALUES(?,?,?,?)",params![name,out.to_string_lossy(),"image",now()]).map_err(|e|e.to_string())?;let id=c.last_insert_rowid();touch(s,&pid);Ok(json!({"id":id,"name":name,"path":out,"kind":"image","created_at":now()}))
}
fn generate_image(s:&AppState,v:&Value)->Result<Value,String>{
 let pid=project_id(v)?;
 let operation=strv(v,"operation")?;
 if !["t2i","i2i"].contains(&operation.as_str()){return Err("不支持的图片生成方式".into())}
 let prompt=strv(v,"prompt")?;
 if prompt.trim().is_empty(){return Err("请输入画面描述".into())}
 let c=db(s,&pid)?;
 let reference_ids:Vec<i64>=v.get("image_media_ids").and_then(Value::as_array).map(|items|items.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
 if operation=="i2i"&&reference_ids.is_empty(){return Err("图生图请至少选择一张参考图".into())}
 let settings=model_settings::load(s)?;
 let selected=generation_channels::resolve(&settings,v,"image",&operation)?;let model=&selected;let legacy=if model.get("_channel_id").is_some(){model}else{&settings[&operation]};if model["provider"]=="qianwen-token-plan"{return qianwen_image::generate(s,&c,&pid,v,model,&prompt)}let configured=model["base_url"].as_str().filter(|x|!x.trim().is_empty()).or_else(||model["url"].as_str().filter(|x|!x.trim().is_empty())).or_else(||legacy["url"].as_str().filter(|x|!x.trim().is_empty())).unwrap_or("");let url=if configured.contains("/v1/generations/") && v.get("video_mode").is_some(){format!("{}/v1/generations/{}",configured.split("/v1/generations/").next().unwrap_or(configured),operation)}else if configured.contains("/v1/generations/"){configured.to_string()}else if !configured.is_empty(){format!("{}/v1/generations/{}",configured.trim_end_matches('/'),operation)}else{String::new()};
 let provider=model["provider"].as_str().unwrap_or("cast");
 if provider!="openai"&&url.is_empty(){return Err("请先配置图片生成 Base URL".into())}
 let images:Vec<String>=reference_ids.into_iter().filter_map(|id|media(&c,Some(id))).filter_map(|m|m["path"].as_str().map(str::to_string)).map(|path|svg::reference_path(Path::new(&path)).map(|p|p.to_string_lossy().into_owned())).collect::<Result<_,_>>()?;
 let client=reqwest::blocking::Client::builder().connect_timeout(std::time::Duration::from_secs(15)).timeout(None).build().map_err(|e|e.to_string())?;
 let api_key=model["api_key"].as_str().or_else(||legacy["api_key"].as_str()).unwrap_or("");
 let request=if provider=="openai"{
  let base_url=model["base_url"].as_str().filter(|x|!x.trim().is_empty()).unwrap_or(&url).trim_end_matches('/');
  if base_url.is_empty(){return Err(format!("请先配置 {} 的 OpenAI Base URL",operation))}
  let endpoint=if base_url.ends_with("/images/generations")||base_url.ends_with("/images/edits"){base_url.to_string()}else{format!("{}/images/{}",base_url,if operation=="i2i"{"edits"}else{"generations"})};
  let model_name=model["model"].as_str().filter(|x|!x.trim().is_empty()).unwrap_or("gpt-image-1");
  let size=match v.get("aspect_ratio").and_then(Value::as_str).unwrap_or("16:9"){"9:16"|"2:3"=>"1024x1536","1:1"=>"1024x1024",_=>"1536x1024"};
  let mut req=if operation=="i2i"{
   let mut form=reqwest::blocking::multipart::Form::new().text("model",model_name.to_string()).text("prompt",prompt.clone()).text("size",size.to_string());
   for image in &images{let part=reqwest::blocking::multipart::Part::file(image).map_err(|e|format!("无法读取参考图 {}：{e}",image))?;form=form.part("image[]",part);}
   if let Some(data)=v.get("mask_data_url").and_then(Value::as_str).filter(|s|!s.is_empty()) { let encoded=data.split_once(',').map(|(_,d)|d).ok_or("蒙版数据无效")?;let bytes=base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|e|format!("蒙版解码失败：{e}"))?;form=form.part("mask",reqwest::blocking::multipart::Part::bytes(bytes).file_name("mask.png").mime_str("image/png").map_err(|e|e.to_string())?); }
   client.post(endpoint).multipart(form)
  }else{
   client.post(endpoint).json(&json!({"model":model_name,"prompt":prompt,"size":size}))
  };
  if !api_key.is_empty(){req=req.bearer_auth(api_key)}
  req
 }else{
 let mut body=json!({"prompt":prompt,"aspect_ratio":v.get("aspect_ratio").and_then(Value::as_str).unwrap_or("16:9")});
 if let Some(mask)=v.get("mask_data_url").and_then(Value::as_str).filter(|s|!s.is_empty()){body["mask_data_url"]=Value::String(mask.to_string());}
 if let Some(size)=v.get("size").and_then(Value::as_str).filter(|s|s.bytes().all(|b|b.is_ascii_digit()||b==b'x')){body["size"]=Value::String(size.to_string());}
  if operation=="i2i"{body["images"]=json!(images);if let Some(first)=body["images"].as_array().and_then(|x|x.first()).cloned(){body["image"]=first;}}
  if model["send_model"]==true{body["model"]=model["model"].clone();}let mut req=client.post(url).json(&body);if !api_key.is_empty(){req=req.bearer_auth(api_key)}req
 };
 let req=request;
 let response=req.send().map_err(|e|format!("图片生成请求失败：{e}"))?;let status=response.status();let content_type=response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|x|x.to_str().ok()).unwrap_or("").to_string();let bytes=response.bytes().map_err(|e|e.to_string())?;
 if !status.is_success(){return Err(format!("生成服务返回 {}：{}",status,String::from_utf8_lossy(&bytes)))}
 let (image,ext)=if bytes.starts_with(b"{"){let result:Value=serde_json::from_slice(&bytes).map_err(|e|format!("无法解析生成结果：{e}"))?;if let Some(encoded)=result.pointer("/data/0/b64_json").or_else(||result.pointer("/data/0/base64")).or_else(||result.get("b64_json")).or_else(||result.get("base64")).and_then(Value::as_str){(base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|e|format!("图片数据解码失败：{e}"))?,"png".to_string())}else if let Some(remote)=result.pointer("/data/0/url").or_else(||result.get("url")).and_then(Value::as_str){let ext=Path::new(remote).extension().and_then(|x|x.to_str()).unwrap_or("png").to_string();let downloaded=client.get(remote).send().and_then(|r|r.error_for_status()).and_then(|r|r.bytes()).map_err(|e|format!("下载生成图片失败：{e}"))?;(downloaded.to_vec(),ext)}else{return Err("生成服务未返回图片 URL 或 base64 数据".into())}}else{(bytes.to_vec(),if content_type.contains("jpeg"){"jpg".into()}else if content_type.contains("webp"){"webp".into()}else{"png".into()})};
 let root=PathBuf::from(project(s,&pid)?["path"].as_str().ok_or("无效项目路径")?);let dir=root.join("assets").join("images");fs::create_dir_all(&dir).map_err(|e|e.to_string())?;let out=dir.join(format!("{}.{}",Uuid::new_v4(),ext));fs::write(&out,image).map_err(|e|e.to_string())?;let name=format!("{}-{}.{}",operation,now(),ext);c.execute("INSERT INTO media(name,path,kind,created_at) VALUES(?,?,?,?)",params![name,out.to_string_lossy(),"image",now()]).map_err(|e|e.to_string())?;let id=c.last_insert_rowid();{let _guard=s.guard.lock().map_err(|_|"本地数据锁不可用")?;touch(s,&pid);}Ok(json!({"id":id,"name":name,"path":out,"kind":"image","created_at":now()}))
}
fn h3_dimensions(ratio:&str,size:Option<&str>)->(i64,i64){
 let snap=|value:i64|((value+16)/32*32).clamp(256,2048);
 if let Some((w,h))=size.and_then(|s|s.split_once('x')).and_then(|(w,h)|Some((w.parse::<i64>().ok()?,h.parse::<i64>().ok()?))).filter(|(w,h)|*w>=256&&*h>=256&&*w<=2048&&*h<=2048){return(snap(w),snap(h))}
 match ratio{"9:16"|"2:3"=>(480,832),"3:2"=>(960,640),"1:1"=>(640,640),_=>(1024,576)}
}
fn h3_frames(seconds:i64)->i64{let requested=seconds.max(1)*24;((requested-5+16)/17)*17+5}
fn media_base64(c:&Connection,id:Option<i64>,label:&str)->Result<String,String>{let id=id.ok_or_else(||format!("{}不能为空",label))?;let item=media(c,Some(id)).ok_or_else(||format!("找不到{}",label))?;let path=item["path"].as_str().ok_or_else(||format!("{}路径无效",label))?;let raster=svg::reference_path(Path::new(path))?;let data=fs::read(raster).map_err(|e|format!("无法读取{}：{e}",label))?;Ok(base64::engine::general_purpose::STANDARD.encode(data))}
fn remote_comfy_url(configured_url:&str,result_url:&str)->String{let host=configured_url.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("").split(':').next().unwrap_or("");if host.is_empty(){result_url.into()}else{result_url.replace("127.0.0.1",host).replace("localhost",host)}}
fn native_video_request(url:&str,body:&Value,reference_mode:bool)->Result<(String,Value),String>{
 let mut body=body.clone();
 body.as_object_mut().ok_or("无效视频请求")?.remove("mode");
 let mut endpoint=url.to_string();
 if reference_mode{
  endpoint=format!("{}/v1/generations/ref2v",url.split("/v1/generations/").next().unwrap_or(url).trim_end_matches('/'));
  return Ok((endpoint,body));
 }
 if let Some(images)=body.as_object_mut().unwrap().remove("reference_images"){
  let images=images.as_array().ok_or("无效参考图片")?;
  if images.is_empty(){return Err("i2v 至少需要一张图片".into())}
  if images.len()>1{
   endpoint=format!("{}/v1/generations/i2v",url.split("/v1/generations/").next().unwrap_or(url));
   body["reference_images"]=json!(images);
  }else{body["start_image"]=images[0].clone();}
 }
 Ok((endpoint,body))
}
fn comfy_video_root(url: &str) -> &str {
 url.split("/v1/generations/").next().unwrap_or(url).trim_end_matches('/')
}

fn generate_comfy_video(s:&AppState,c:&Connection,pid:&str,v:&Value,operation:&str,prompt:&str,url:&str,api_key:&str)->Result<Value,String>{
 let body=if v.get("_resume").is_some(){Value::Null}else {
 let (width,height)=h3_dimensions(v.get("aspect_ratio").and_then(Value::as_str).unwrap_or("16:9"),v.get("size").and_then(Value::as_str));let mut body=json!({"prompt":prompt,"width":width,"height":height,"frames":h3_frames(v.get("duration").and_then(Value::as_i64).unwrap_or(5))});
 if let Some(model)=v.get("_send_model"){body["model"]=model.clone();}
 // Reference arrays preserve the order used by Picture/Video/Audio prompts.
 if operation=="i2v"||operation=="ref2v"{
  let ids:Vec<i64>=v.get("image_media_ids").and_then(Value::as_array).map(|xs|xs.iter().filter_map(Value::as_i64).collect()).unwrap_or_else(||opti(v,"image_media_id").into_iter().collect());
  if ids.is_empty()&&operation=="i2v"{return Err("i2v 至少需要一张图片".into())}
  let images=ids.into_iter().map(|id|media_base64(c,Some(id),"输入图片")).collect::<Result<Vec<_>,_>>()?;
  if !images.is_empty(){body["reference_images"]=json!(images);}
  if operation=="i2v"&&v.get("video_mode").and_then(Value::as_str)==Some("i2v"){body["mode"]=json!("reference")}
 }
 if operation=="ref2v"{for (field,key,label) in [("reference_videos","reference_video_media_ids","参考视频"),("reference_audios","reference_audio_media_ids","参考音频")]{let ids=reference_media_ids(v,key)?;if !ids.is_empty(){body[field]=json!(ids.into_iter().map(|id|media_base64(c,Some(id),label)).collect::<Result<Vec<_>,_>>()?);}}}
 if operation=="fl2v"{if let Some(id)=opti(v,"first_media_id"){body["start_image"]=Value::String(media_base64(c,Some(id),"首帧")?)}if let Some(id)=opti(v,"last_media_id"){body["end_image"]=Value::String(media_base64(c,Some(id),"尾帧")?)}}
 body
 };
 let client=generation_http::client_builder(url).timeout(std::time::Duration::from_secs(60)).build().map_err(|e|e.to_string())?;
 // Native H3 and RunningHub adapters share routes but have different image contracts.
 let health=if v.get("_resume").is_none(){
  let endpoint=format!("{}/health",url.split("/v1/generations/").next().unwrap_or(url));
  let mut request=client.get(endpoint).timeout(std::time::Duration::from_secs(5));
  if !api_key.is_empty(){request=request.bearer_auth(api_key)}
  request.send().ok().filter(|r|r.status().is_success()).and_then(|r|r.json::<Value>().ok())
 }else{None};
 let (request_url,body)=if health.as_ref().is_some_and(|h|h["native_video"].is_object()){
  let (endpoint,body)=native_video_request(url,&body,operation=="ref2v")?;
  (endpoint,body)
 }else{(url.to_string(),body)};
 let url=request_url.as_str();
 let (gid,submission)=if let Some(resume)=v.get("_resume") {
  (intv(resume,"generation_row_id")?,json!({"generation_id":strv(resume,"generation_id")?}))
 } else {
 let created=now();c.execute("INSERT INTO generations(operation,status,prompt,request_json,created_at,updated_at) VALUES(?,?,?,?,?,?)",params![operation,"running",prompt,body.to_string(),created,created]).map_err(|e|e.to_string())?;let gid=c.last_insert_rowid();
let submission_client=generation_http::submission_client_builder(url).build().map_err(|e|e.to_string())?;let mut request=submission_client.post(url).json(&body);if !api_key.is_empty(){request=request.bearer_auth(api_key)}let response=request.send().map_err(|e|{let error=generation_http::request_error(&e,url);let _=c.execute("UPDATE generations SET status='failed',error=?,updated_at=? WHERE id=?",params![error,now(),gid]);error})?;let status=response.status();let headers:Vec<String>=response.headers().iter().map(|(k,v)|format!("{}: {}",k,v.to_str().unwrap_or("?"))).collect();let response_body=response.text().map_err(|e|format!("无法读取生成服务响应：{e}"))?;eprintln!("[video-gen] status={} headers={:?} body_len={}",status,headers,response_body.len());if !status.is_success(){let detail=response_body.chars().take(1200).collect::<String>();let _=c.execute("UPDATE generations SET status='failed',error=?,updated_at=? WHERE id=?",params![format!("POST {}\n{}\n{}",url,status,detail),now(),gid]);return Err(format!("生成服务返回 {status}（{url}）：\n{}",detail))}let submission:Value=serde_json::from_str(&response_body).map_err(|_|format!("生成服务返回的不是 JSON（地址：{url}）：{}",response_body.chars().take(300).collect::<String>()))?;
 (gid,submission)
 };
 let generation_id=submission.get("generation_id").and_then(Value::as_str).ok_or("生成服务未返回 generation_id；请确认地址是 /v1/generations/t2v、i2v、ref2v 或 fl2v")?;if let Some(job)=opti(v,"_job_id") {
  let mut payload = v.clone();
  payload.as_object_mut().ok_or("视频请求无效")?.remove("_resume");
  let workspace_models=v.get("_resume").is_none_or(|resume|resume["workspace_models"]==true);
  let resume=json!({"payload":payload,"generation_row_id":gid,"generation_id":generation_id,"url":url,"operation":operation,"workspace_models":workspace_models});
  c.execute("UPDATE background_jobs SET resume_json=?,updated_at=? WHERE id=?",params![resume.to_string(),now(),job]).map_err(|e|e.to_string())?;
 }
 let base=comfy_video_root(url);
 let result=loop {std::thread::sleep(std::time::Duration::from_secs(2));let item:Value=client.get(format!("{base}/v1/generations/{generation_id}")).bearer_auth(api_key).send().and_then(|r|r.error_for_status()).and_then(|r|r.json()).map_err(|e|format!("查询生成进度失败：{e}"))?;match item.get("status").and_then(Value::as_str){Some("completed")=>{break item},Some("failed")|Some("cancelled")=>{let err=item.get("error").map(Value::to_string).unwrap_or_else(||"任务失败".into());let _=c.execute("UPDATE generations SET status='failed',error=?,updated_at=? WHERE id=?",params![err,now(),gid]);return Err(format!("视频生成失败：{err}"))},_=>{}}}
 ;let output_url=result.get("result").and_then(Value::as_array).and_then(|x|x.first()).and_then(|x|x.get("url")).and_then(Value::as_str).ok_or("视频任务已完成，但未返回可下载的视频地址")?;let output_url=remote_comfy_url(url,output_url);let download_client=generation_http::submission_client_builder(&output_url).build().map_err(|e|e.to_string())?;let video=download_client.get(&output_url).send().and_then(|r|r.error_for_status()).and_then(|r|r.bytes()).map_err(|e|format!("下载生成视频失败：{e}"))?;
 save_generated_video(s, c, pid, v, operation, gid, "mp4", &video, &result)
}
fn reference_media_ids(v:&Value,key:&str)->Result<Vec<i64>,String>{
 match v.get(key){None|Some(Value::Null)=>Ok(vec![]),Some(Value::Array(xs))=>{let mut ids=Vec::new();for x in xs{let id=x.as_i64().ok_or_else(||format!("{key} 必须是媒体 ID 数组"))?;if !ids.contains(&id){ids.push(id)}}Ok(ids)},_=>Err(format!("{key} 必须是媒体 ID 数组"))}
}
fn validate_video_request(s: &AppState, c: &Connection, v: &Value) -> Result<(String, Value), String> {
 let images = reference_media_ids(v, "image_media_ids")?;
 let videos = reference_media_ids(v, "reference_video_media_ids")?;
 let audios = reference_media_ids(v, "reference_audio_media_ids")?;
 let reference_mode = v["operation"] == "ref2v" || !videos.is_empty() || !audios.is_empty();
 let mode = v["video_mode"].as_str().or(reference_mode.then_some("ref2v"));
 let operation = match mode {
  Some("t2v") => {
   if !images.is_empty() || opti(v, "image_media_id").is_some() || opti(v, "first_media_id").is_some() || opti(v, "last_media_id").is_some() {
    return Err("文生视频不使用参考图或首尾帧".into());
   }
   "t2v"
  }
  Some("fl2v") => {
   if opti(v, "first_media_id").is_none() { return Err("请选择首帧".into()); }
   if !images.is_empty() || opti(v, "image_media_id").is_some() { return Err("首尾帧模式不支持参考图".into()); }
   "fl2v"
  }
  Some("i2v" | "ref2v") => {
   if images.is_empty() && videos.is_empty() && audios.is_empty() {
    return Err("全能参考至少需要一种参考素材（图片、视频或音频）".into());
   }
   if images.len() > 9 || videos.len() > 3 || audios.len() > 3 {
    return Err("全能参考最多支持 9 张图片、3 个视频和 3 个音频".into());
   }
   if opti(v, "first_media_id").is_some() || opti(v, "last_media_id").is_some() {
    return Err("全能参考模式不支持首尾帧".into());
   }
   "ref2v"
  }
  Some(_) => return Err("未知视频生成模式".into()),
  None if !images.is_empty() || opti(v, "image_media_id").is_some() => "i2v",
  None if opti(v, "first_media_id").is_some() || opti(v, "last_media_id").is_some() => "fl2v",
  None => "t2v",
 };
 if strv(v, "prompt")?.trim().is_empty() { return Err("请输入视频画面描述".into()); }
 if operation != "ref2v" && (!videos.is_empty() || !audios.is_empty()) {
  return Err("音视频参考仅支持全能参考模式".into());
 }
 for (ids, kind, label) in [(&videos, "video", "参考视频"), (&audios, "audio", "参考音频")] {
  for id in ids {
   if media(c, Some(*id)).is_none_or(|item| item["kind"] != kind) {
    return Err(format!("所选{label}不存在或类型不符"));
   }
  }
 }
 for id in images.iter().copied().chain(["image_media_id", "first_media_id", "last_media_id"].iter().filter_map(|key| opti(v,key))) {
  if media(c, Some(id)).is_none_or(|item| item["kind"] != "image") {
   return Err("所选媒体不存在".into());
  }
 }
 for (field, table, label) in [("clip_id", "clips", "片段"), ("scene_id", "scenes", "场景")] {
  if let Some(id) = opti(v, field) {
   let exists: bool = c.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id=?)"), [id], |r| r.get(0))
    .map_err(|e| e.to_string())?;
   if !exists { return Err(format!("{label}不存在")); }
  }
 }
 let settings = model_settings::load(s)?;
 let mut config = generation_channels::resolve(&settings, v, "video", operation)?;
 if config.get("_channel_id").is_none() {
  let legacy = if operation == "ref2v" && !settings["ref2v"].is_object() { &settings["i2v"] } else { &settings[operation] };
  if let Some(legacy) = legacy.as_object() {
   if config.is_null() { config = json!({}); }
   for (key, value) in legacy {
    if config.get(key).is_none_or(|existing| existing.is_null() || existing.as_str() == Some("")) {
     config[key] = value.clone();
    }
   }
  }
 }
 if config["provider"] != "qianwen-token-plan" && ["base_url", "url"].iter().all(|key| config[key].as_str().is_none_or(|url|url.trim().is_empty())) {
  return Err("请先配置视频生成 Base URL".into());
 }
 Ok((operation.into(), config))
}

fn generate_video(s: &AppState, v: &Value) -> Result<Value, String> {
 let pid = project_id(v)?;
 let c = db(s, &pid)?;
 let (operation, model) = validate_video_request(s, &c, v)?;
 let prompt = strv(v, "prompt")?;
 if model["provider"] == "qianwen-token-plan" {
  return qianwen_video::generate(s, &c, &pid, v, &operation, &prompt, &model);
 }
 let configured = model["base_url"].as_str().filter(|url|!url.trim().is_empty()).or_else(||model["url"].as_str())
  .ok_or("请先配置视频生成 Base URL")?;
 let url = if configured.contains("/v1/generations/") && operation != "ref2v" {
  configured.to_string()
 } else {
  let root = comfy_video_root(configured);
  format!("{root}/v1/generations/{operation}")
 };
 let mut request = v.clone();
 if let Some(id) = model.get("_channel_id") {
  request["channel_id"] = id.clone();
  request["model"] = model["model"].clone();
 }
 if model["send_model"] == true { request["_send_model"] = model["model"].clone(); }
 generate_comfy_video(s, &c, &pid, &request, &operation, &prompt, &url, model["api_key"].as_str().unwrap_or(""))
}

fn save_generated_video(
 s: &AppState, c: &Connection, pid: &str, v: &Value, operation: &str, gid: i64,
 ext: &str, bytes: &[u8], result: &Value,
) -> Result<Value, String> {
 if bytes.is_empty() { return Err("生成服务返回的视频为空".into()); }
 let dir = PathBuf::from(strv(&project(s, pid)?, "path")?).join("assets/videos");
 fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
 let out = dir.join(format!("{}.{ext}", Uuid::new_v4()));
 fs::write(&out, bytes).map_err(|e| e.to_string())?;
 let saved = (|| {
  let tx = c.unchecked_transaction().map_err(|e| e.to_string())?;
  let name = format!("{operation}-{gid}.{ext}");
  let created = now();
  tx.execute("INSERT INTO media(name,path,kind,created_at) VALUES(?,?,'video',?)",
   params![name, out.to_string_lossy(), created]).map_err(|e| e.to_string())?;
  let id = tx.last_insert_rowid();
  let context_changed = scene_generation::attach_result(&tx, v, id)?;
  let mut saved = json!({"id":id,"name":name,"path":out,"kind":"video","created_at":created});
  if context_changed { saved["generation_context_changed"] = json!(true); }
  tx.execute("UPDATE generations SET status='completed',result_json=?,error=NULL,updated_at=? WHERE id=?",
   params![result.to_string(), now(), gid]).map_err(|e| e.to_string())?;
  if let Some(job) = opti(v, "_job_id") {
   tx.execute("UPDATE background_jobs SET status='completed',result_json=?,error=NULL,updated_at=? WHERE id=?",
    params![saved.to_string(), now(), job]).map_err(|e| e.to_string())?;
  }
  tx.commit().map_err(|e| e.to_string())?;
  Ok(saved)
 })();
 if saved.is_err() { let _ = fs::remove_file(&out); }
 let _guard = s.guard.lock().map_err(|_|"本地数据锁不可用")?;
 if saved.is_ok() { touch(s, pid); }
 saved
}

fn delete_clip_video(s:&AppState,v:&Value)->Result<Value,String>{
 let mut c=db(s,&project_id(v)?)?;remove_clip_video(&mut c,intv(v,"clip_id")?,intv(v,"media_id")?)?;Ok(json!({"ok":true}))
}
fn remove_clip_video(c:&mut Connection,clip:i64,mid:i64)->Result<(),String>{
 let tx=c.transaction().map_err(|e|e.to_string())?;
 tx.execute("DELETE FROM clip_videos WHERE clip_id=? AND media_id=?",params![clip,mid]).map_err(|e|e.to_string())?;
 tx.execute("UPDATE clips SET video_media_id=(SELECT MIN(media_id) FROM clip_videos WHERE clip_id=?) WHERE id=? AND video_media_id=?",params![clip,clip,mid]).map_err(|e|e.to_string())?;
 tx.commit().map_err(|e|e.to_string())?;Ok(())
}
// A total order across project databases keeps equal-second jobs stable between pages.
fn job_key(job:&Value)->(i64,&str,i64){
 (job["created_at"].as_str().unwrap_or("0").parse().unwrap_or(0),job["project_id"].as_str().unwrap_or(""),job["id"].as_i64().unwrap_or(0))
}
fn project_jobs(c:&Connection,p:&Value,v:&Value)->Result<Vec<Value>,String>{
 let pid=strv(p,"id")?;
 let status=v["status"].as_str().unwrap_or("all");
 let cursor=v.get("before").or_else(||v.get("through"));
 let through=v.get("through").is_some();
 let time=cursor.map(|x|job_key(x).0).unwrap_or(i64::MAX);
 let cursor_pid=cursor.map(|x|job_key(x).1).unwrap_or("");
 let cursor_id=cursor.map(|x|job_key(x).2).unwrap_or(i64::MAX);
 let limit=if through {i64::MAX-1} else {v["limit"].as_i64().unwrap_or(20).clamp(1,100)};
 let mut q=c.prepare("SELECT id,operation,status,prompt,created_at,updated_at,result_json,error,request_json FROM background_jobs
 WHERE (?1='all' OR status=?1) AND
 ((?6=0 AND (CAST(created_at AS INTEGER),?5,id)<(?2,?3,?4)) OR
  (?6=1 AND (CAST(created_at AS INTEGER),?5,id)>=(?2,?3,?4)))
 ORDER BY CAST(created_at AS INTEGER) DESC,id DESC LIMIT ?7").map_err(|e|e.to_string())?;
 let rows=q.query_map(params![status, time, cursor_pid, cursor_id, pid, through, limit + 1],|r|{let request=r.get::<_,Option<String>>(8)?.and_then(|s|serde_json::from_str::<Value>(&s).ok());Ok(json!({"id":r.get::<_,i64>(0)?,"operation":r.get::<_,String>(1)?,"status":r.get::<_,String>(2)?,"prompt":r.get::<_,String>(3)?,"created_at":r.get::<_,String>(4)?,"updated_at":r.get::<_,String>(5)?,"result":r.get::<_,Option<String>>(6)?.and_then(|s|serde_json::from_str::<Value>(&s).ok()),"error":r.get::<_,Option<String>>(7)?,"scene_id":request.as_ref().and_then(|v|opti(v,"scene_id")),"clip_id":request.as_ref().and_then(|v|opti(v,"clip_id")),"project_id":pid,"project_name":p["name"]}))}).map_err(|e|e.to_string())?;

 rows.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())
}
fn list_jobs(s:&AppState,v:&Value)->Result<Value,String>{
 let mut items=Vec::new();
 let mut older=false;
 for p in registry(s)? {
  if let Some(pid)=v.get("project_id").and_then(Value::as_str) {
   if p["id"].as_str()!=Some(pid) {continue;}
  }
  let c=db(s,&strv(&p,"id")?)?;
  items.extend(project_jobs(&c,&p,v)?);
  if let Some(cursor)=v.get("through") {
   older |= !project_jobs(&c,&p,&json!({"status":v["status"],"before":cursor,"limit":1}))?.is_empty();
  }
 }
 items.sort_by(|a,b|job_key(b).cmp(&job_key(a)));
 let limit=v["limit"].as_u64().unwrap_or(20).clamp(1,100) as usize;
 let has_more=if v.get("through").is_some(){older}else{items.len()>limit};
 if v.get("through").is_none(){items.truncate(limit);}
 let next=items.last().map(|j|json!({"created_at":j["created_at"],"project_id":j["project_id"],"id":j["id"]}));
 Ok(json!({"items":items,"next_cursor":next,"has_more":has_more}))
}
fn tracked_generation(s: &AppState, path: &str, v: &Value) -> Result<Value, String> {
 if v.get("_resume").is_some() {
  return Err("请通过 /tasks/resume-video 提交本地 job_id 恢复视频任务".into());
 }
 let admission = s.guard.lock().map_err(|_| "本地数据锁不可用")?;
 let pid = project_id(v)?;
 let c = db(s, &pid)?;
 let mut request = v.clone();
 let fields = request.as_object_mut().ok_or("任务参数必须为对象")?;
 fields.retain(|key, _| !key.starts_with('_'));
 if path == "/generations/video" && !request["scene_id"].is_null() {
  return Err("一镜到底请使用场景视频生成接口，片段视频使用 clip_id".into());
 }
 let mut request = match path {
  "/generations/scene-video" => scene_generation::prepare_scene(s, &c, &pid, &request)?,
  "/generations/video" if !request["clip_id"].is_null() => scene_generation::prepare_clip(s, &c, &pid, &request)?,
  _ => request,
 };
 let t = now();
 c.execute("INSERT INTO background_jobs(operation,status,prompt,created_at,updated_at,request_json) VALUES(?,'running',?,?,?,?)",
  params![path, request["prompt"].as_str().or_else(|| request["text"].as_str())
   .unwrap_or(if path == "/generations/asr" { "音频转写" } else { "剧集合并" }), t, t, request.to_string()])
  .map_err(|e| e.to_string())?;
 let id = c.last_insert_rowid();
 drop(admission);
 request["_job_id"] = json!(id);
 let result = match path {
  "/generations/image" => generate_image(s, &request),
  "/generations/video" | "/generations/scene-video" => generate_video(s, &request),
  "/generations/tts" => tts::generate(s, &request),
  "/generations/asr" => asr::transcribe(s, &request),
  _ => merge_episode(s, &request),
 };
 let (status, output, error) = match &result {
  Ok(value) => ("completed", Some(value.to_string()), None),
  Err(error) => ("failed", None, Some(error.clone())),
 };
 c.execute("UPDATE background_jobs SET status=?,result_json=?,error=?,updated_at=? WHERE id=?",
  params![status, output, error, now(), id]).map_err(|e| e.to_string())?;
 result
}
fn stored_video_resume(c: &Connection, raw: Option<String>) -> Result<Value, String> {
 let missing = "缺少有效的远程任务记录，服务端任务可能仍在执行，请勿重复提交";
 let resume: Value = raw.and_then(|data| serde_json::from_str(&data).ok()).ok_or(missing)?;
 let operation = resume["operation"].as_str().ok_or(missing)?;
 if !["t2v", "i2v", "ref2v", "fl2v"].contains(&operation)
  || !resume["generation_id"].as_str().is_some_and(|id| !id.trim().is_empty())
  || !resume["payload"]["prompt"].is_string()
  || !(resume["provider"].is_null() || resume["provider"] == "qianwen-token-plan")
 {
  return Err(missing.into());
 }
 let url = reqwest::Url::parse(resume["url"].as_str().ok_or(missing)?).map_err(|_| missing)?;
 if !["http", "https"].contains(&url.scheme()) || url.host_str().is_none() {
  return Err(missing.into());
 }
 let generation = resume["generation_row_id"].as_i64().ok_or(missing)?;
 let exists: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM generations WHERE id=? AND operation=?)",
  params![generation, operation], |r| r.get(0)).map_err(|e| e.to_string())?;
 if !exists { return Err(missing.into()); }
 Ok(resume)
}

fn resume_video_model(settings: &Value, resume: &Value, payload: &Value, operation: &str) -> Result<Value, String> {
 let mut model = generation_channels::resolve(settings, payload, "video", operation)?;
 let mismatch = "续查视频任务需要与原任务服务地址匹配的渠道配置";
 let stored_url = strv(resume, "url")?;
 let qwen = resume["provider"] == "qianwen-token-plan";
 if qwen != (model["provider"] == "qianwen-token-plan") { return Err(mismatch.into()); }
 let (configured, original) = if qwen {
  (qianwen_video::api_root(&model)?, stored_url.as_str())
 } else {
  let legacy = if model.get("_channel_id").is_some() { &model } else { &settings[operation] };
  let configured = model["base_url"].as_str().filter(|url| !url.trim().is_empty())
   .or_else(||model["url"].as_str()).or_else(||legacy["url"].as_str()).ok_or(mismatch)?;
  let root = comfy_video_root(configured).to_string();
  model["api_key"] = json!(model["api_key"].as_str().or_else(||legacy["api_key"].as_str()).unwrap_or(""));
  (root, comfy_video_root(&stored_url))
 };
 let original = reqwest::Url::parse(original).map_err(|_| mismatch)?;
 if !reqwest::Url::parse(&configured).is_ok_and(|configured| configured == original) { return Err(mismatch.into()); }
 Ok(model)
}

fn resume_existing_video(s: &AppState, c: &Connection, pid: &str, id: i64, resume: &Value) -> Result<Value, String> {
 let result = (|| {
  let mut payload = resume["payload"].clone();
  payload["_job_id"] = json!(id);
  payload["_resume"] = resume.clone();
  let operation = strv(resume, "operation")?;
  let settings = model_settings::load(s)?;
  let model = resume_video_model(&settings, resume, &payload, &operation).or_else(|error| {
   // Pending tasks from before the workspace migration can still use their project's original channel.
   if resume["workspace_models"] != true {
    if let Some(legacy) = model_settings::legacy_from_connection(c)? {
     return resume_video_model(&legacy, resume, &payload, &operation);
    }
   }
   Err(error)
  })?;
  let prompt = strv(&payload, "prompt")?;
  if resume["provider"] == "qianwen-token-plan" {
   qianwen_video::generate(s, c, pid, &payload, &operation, &prompt, &model)
  } else {
   let key = model["api_key"].as_str().unwrap_or("");
   generate_comfy_video(s, c, pid, &payload, &operation, &prompt, &strv(resume, "url")?, key)
  }
 })();
 if let Err(error) = &result {
  c.execute("UPDATE background_jobs SET status='failed',error=?,updated_at=? WHERE id=? AND status='running'",
   params![error, now(), id]).map_err(|e| e.to_string())?;
 }
 result
}

fn resume_video_job(s: &AppState, v: &Value) -> Result<Value, String> {
 let pid = project_id(v)?;
 let id = intv(v, "job_id")?;
 let mut c = db(s, &pid)?;
 let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
 let (operation, status, result, raw): (String, String, Option<String>, Option<String>) = tx.query_row(
  "SELECT operation,status,result_json,resume_json FROM background_jobs WHERE id=?", [id],
  |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
 ).optional().map_err(|e| e.to_string())?.ok_or("视频任务不存在")?;
 if !["/generations/video", "/generations/scene-video"].contains(&operation.as_str()) {
  return Err("任务类型无法恢复为视频".into());
 }
 match status.as_str() {
  "completed" => return result.and_then(|value| serde_json::from_str(&value).ok()).ok_or("已完成任务缺少视频结果".into()),
  "running" => return Err("视频任务正在运行，请查询后台任务状态".into()),
  "failed" | "interrupted" => {}
  _ => return Err("当前视频任务状态无法恢复".into()),
 }
 let resume = stored_video_resume(&tx, raw)?;
 tx.execute("UPDATE background_jobs SET status='running',error=NULL,updated_at=? WHERE id=?",
  params![now(), id]).map_err(|e| e.to_string())?;
 tx.commit().map_err(|e| e.to_string())?;
 resume_existing_video(s, &c, &pid, id, &resume)
}

fn recover_jobs(s: &AppState, pid: &str, c: &Connection) -> Result<(), String> {
 let rows = {
  let mut query = c.prepare("SELECT id,resume_json FROM background_jobs WHERE status IN ('running','interrupted')")
   .map_err(|e| e.to_string())?;
  let rows = query.query_map([], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,Option<String>>(1)?))).map_err(|e| e.to_string())?;
  rows.collect::<Result<Vec<_>,_>>().map_err(|e| e.to_string())?
 };
 for (id, raw) in rows {
  let resume = match stored_video_resume(c, raw) {
   Ok(resume) => resume,
   Err(error) => {
    c.execute("UPDATE background_jobs SET status='interrupted',error=?,updated_at=? WHERE id=?",
     params![error, now(), id]).map_err(|e| e.to_string())?;
    continue;
   }
  };
  c.execute("UPDATE background_jobs SET status='running',error=NULL,updated_at=? WHERE id=?",
   params![now(), id]).map_err(|e| e.to_string())?;
  let state = s.clone();
  let pid = pid.to_string();
  std::thread::spawn(move || {
   if let Ok(c) = db(&state, &pid) {
    let _ = resume_existing_video(&state, &c, &pid, id, &resume);
   }
  });
 }
 Ok(())
}

fn clip_script(c:&Connection,id:i64)->Result<Value,String>{
 let raw=c.query_row("SELECT value FROM clip_scripts WHERE clip_id=?",[id],|r|r.get::<_,String>(0)).optional().map_err(|e|e.to_string())?;
 Ok(raw.and_then(|v|serde_json::from_str(&v).ok()).unwrap_or(json!({})))
}
fn script_command(s:&AppState,v:&Value,action:&str)->Result<Value,String>{
 let pid=project_id(v)?;let mut c=db(s,&pid)?;
 let episode_id=opti(v,"episode_id");
 let key=episode_id.map(|id|format!("script_draft_episode_{id}")).unwrap_or_else(||"script_draft".into());
 if let Some(id)=episode_id{if c.query_row("SELECT id FROM episodes WHERE id=?",[id],|r|r.get::<_,i64>(0)).optional().map_err(|e|e.to_string())?.is_none(){return Err("剧集不存在".into())}}
 if action=="load"{let raw=c.query_row("SELECT value FROM settings WHERE key=?",[&key],|r|r.get::<_,String>(0)).optional().map_err(|e|e.to_string())?;return Ok(raw.and_then(|v|serde_json::from_str(&v).ok()).unwrap_or(Value::Null))}
 let draft=v.get("draft").ok_or("缺少脚本")?;
 strv(draft,"title")?;draft["clips"].as_array().ok_or("缺少片段")?;
 let tx=c.transaction().map_err(|e|e.to_string())?;
 let result=if action=="publish"{if let Some(id)=episode_id{update_script_episode(&tx,id,draft)?}else{publish_script(&tx,draft)?}}else{json!({"ok":true})};
 let saved=result.get("draft").unwrap_or(draft);
 tx.execute("INSERT INTO settings(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,saved.to_string()]).map_err(|e|e.to_string())?;
 tx.commit().map_err(|e|e.to_string())?;touch(s,&pid);Ok(result)
}
fn validate_script(draft:&Value)->Result<(),String>{
 let title=strv(draft,"title")?;let clips=draft["clips"].as_array().ok_or("缺少片段")?;
 if title.trim().is_empty()||clips.is_empty()||clips.iter().any(|clip|clip["description"].as_str().unwrap_or("").trim().is_empty()){return Err("请填写剧集标题和每个片段的描述".into())}
 if clips.iter().any(|clip|clip.get("references").is_some_and(|refs|refs.as_array().map(|items|items.iter().any(|item|!item.is_string())).unwrap_or(true))){return Err("参考图描述必须为文字列表".into())}
 if clips.iter().any(|clip|clip.get("mode").is_some_and(|mode|mode!="t2v"&&mode!="fl2v"&&mode!="i2v")){return Err("片段模式无效".into())}
 Ok(())
}
fn save_script_clip(c:&Connection,id:i64,clip:&Value)->Result<(),String>{
 let references=clip.get("references").and_then(Value::as_array).cloned().unwrap_or_else(||vec![json!(clip["reference"].as_str().unwrap_or(""))]);
 let reference=references.first().and_then(Value::as_str).unwrap_or("");
 let script=json!({"first":clip["first"].as_str().unwrap_or(""),"last":clip["last"].as_str().unwrap_or(""),"reference":reference,"references":references});
 c.execute("INSERT INTO clip_scripts VALUES(?,?) ON CONFLICT(clip_id) DO UPDATE SET value=excluded.value",params![id,script.to_string()]).map_err(|e|e.to_string())?;
 let raw=c.query_row("SELECT value FROM clip_options WHERE clip_id=?",[id],|r|r.get::<_,String>(0)).optional().map_err(|e|e.to_string())?;
 let mut options=raw.and_then(|v|serde_json::from_str::<Value>(&v).ok()).filter(Value::is_object).unwrap_or(json!({"duration":5,"aspect_ratio":"16:9","size":"1344x768"}));
 let mode=clip["mode"].as_str().unwrap_or(if references.iter().any(|item|!item.as_str().unwrap_or("").is_empty()){"i2v"}else{"fl2v"});
 options["video_mode"]=json!(mode);options["custom"]=json!(true);
 options["first"]=json!(mode=="fl2v");options["last"]=json!(mode=="fl2v");options["reference"]=json!(mode=="i2v");
 c.execute("INSERT INTO clip_options VALUES(?,?) ON CONFLICT(clip_id) DO UPDATE SET value=excluded.value",params![id,options.to_string()]).map_err(|e|e.to_string())?;
 Ok(())
}
fn update_script_episode(c:&Connection,eid:i64,draft:&Value)->Result<Value,String>{
 validate_script(draft)?;
 if c.execute("UPDATE episodes SET title=? WHERE id=?",params![strv(draft,"title")?,eid]).map_err(|e|e.to_string())?!=1{return Err("剧集不存在".into())}
 let existing={let mut query=c.prepare("SELECT id FROM clips WHERE episode_id=?").map_err(|e|e.to_string())?;let rows=query.query_map([eid],|row|row.get::<_,i64>(0)).map_err(|e|e.to_string())?;rows.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?};
 let mut kept=std::collections::HashSet::new();let mut saved=draft.clone();
 for (i,clip) in saved["clips"].as_array_mut().ok_or("缺少片段")?.iter_mut().enumerate(){
  let id=if let Some(id)=opti(clip,"clip_id"){
   if !existing.contains(&id)||!kept.insert(id){return Err("片段不属于当前剧集或重复引用".into())}
   c.execute("UPDATE clips SET description=?,sort_order=? WHERE id=? AND episode_id=?",params![strv(clip,"description")?,i as i64,id,eid]).map_err(|e|e.to_string())?;id
  }else{
   let id=insert_script_clip(c,eid,i,clip)?;
   kept.insert(id);id
  };
  save_script_clip(c,id,clip)?;clip["clip_id"]=json!(id);
 }
 for id in existing{if !kept.contains(&id){c.execute("DELETE FROM clips WHERE id=? AND episode_id=?",params![id,eid]).map_err(|e|e.to_string())?;}}
 scenes::check_contiguous(scenes::clip_order(c,eid)?.into_iter().map(|(_,scene)|scene))?;
 Ok(json!({"episode_id":eid,"draft":saved}))
}
fn insert_script_clip(c:&Connection,eid:i64,index:usize,clip:&Value)->Result<i64,String>{
 let fallback=format!("clip{:03}",index+1);
 let title=clip["title"].as_str().filter(|title|!title.trim().is_empty()).unwrap_or(&fallback);
 let parent=scenes::insert_parent(c,eid,title)?;
 let id=scenes::next_clip_id(c)?;
 c.execute("INSERT INTO clips(id,episode_id,scene_id,title,description,sort_order,created_at) VALUES(?,?,?,?,?,?,?)",
    params![id,eid,parent,title,strv(clip,"description")?,index as i64,now()]).map_err(|e|e.to_string())?;
 Ok(id)
}
fn publish_script(c:&Connection,draft:&Value)->Result<Value,String>{
 validate_script(draft)?;
 let title=strv(draft,"title")?;let clips=draft["clips"].as_array().ok_or("缺少片段")?;
 let previous=c.query_row("SELECT value FROM settings WHERE key='script_publication'",[],|r|r.get::<_,String>(0)).optional().map_err(|e|e.to_string())?.and_then(|v|serde_json::from_str::<Value>(&v).ok());
 if let Some(previous)=previous{if previous["draft"]==*draft{let id=intv(&previous,"episode_id")?;if c.query_row("SELECT id FROM episodes WHERE id=?",[id],|r|r.get::<_,i64>(0)).optional().map_err(|e|e.to_string())?.is_some(){return Ok(json!({"episode_id":id}))}}}
 c.execute("INSERT INTO episodes(title,description,sort_order,created_at) VALUES(?,'',(SELECT COALESCE(MAX(sort_order),-1)+1 FROM episodes),?)",params![title,now()]).map_err(|e|e.to_string())?;let eid=c.last_insert_rowid();
 for (i,clip) in clips.iter().enumerate(){
  let id=insert_script_clip(c,eid,i,clip)?;
  save_script_clip(c,id,clip)?;
 }
 c.execute("INSERT INTO settings(key,value) VALUES('script_publication',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[json!({"draft":draft,"episode_id":eid}).to_string()]).map_err(|e|e.to_string())?;Ok(json!({"episode_id":eid}))
}
fn rename_media(c:&Connection,v:&Value)->Result<(),String>{
    let name=strv(v,"name")?;
    if name.trim().is_empty(){return Err("名称不能为空".into())}
    c.execute("UPDATE media SET name=? WHERE id=?",params![name.trim(),intv(v,"id")?]).map_err(|e|e.to_string())?;
    Ok(())
}
fn manage_media(s:&AppState,v:&Value,delete:bool)->Result<Value,String>{
 let mut c=db(s,&project_id(v)?)?;let tx=c.transaction().map_err(|e|e.to_string())?;let id=intv(v,"id")?;
 if media(&tx,Some(id)).is_none(){return Err("素材不存在".into())}
 if delete{catalog::trash(&tx,id)?;}else{rename_media(&tx,v)?;}
 tx.commit().map_err(|e|e.to_string())?;Ok(json!({"ok":true}))
}
fn dispatch(state:&AppState,method:String,path:String,payload:Option<Value>)->Result<Value,String>{let v=payload.unwrap_or(Value::Null);if method=="POST" && ["/canvas/load","/canvas/save"].contains(&path.as_str()){let _lock=state.guard.lock().map_err(|_|"本地数据锁不可用")?;return canvas::command(state,&v,path=="/canvas/save")}if method=="POST" && ["/editor/projects","/editor/save"].contains(&path.as_str()){let _lock=state.guard.lock().map_err(|_|"本地数据锁不可用")?;return editor::projects(state,&v,path=="/editor/save")}if method=="POST" && path=="/media/audio-waveform"{return audio_waveform::get(state,&v)}if method=="POST" && path=="/media/trim-video"{return editor::trim_video(state,&v)}if method=="POST" && ["/media/extract-audio","/media/trim-audio"].contains(&path.as_str()){return editor::process_audio(state,&v,path=="/media/extract-audio")}if method=="POST" && path=="/editor/probe"{return editor::command(state,&v,false)}if method=="POST" && path=="/editor/export"{return editor::command(state,&v,true)}if method=="POST" && path=="/storyboard/validate"{return storyboard::validate(state,&v)}if method=="POST" && path=="/storyboard/generate"{return storyboard::generate(state,&v)}if method=="POST" && path=="/storyboard/plan"{return storyboard::plan(state,&v)}if method=="POST" && path=="/speech/transcribe"{return asr::transcribe(state,&v)}if method=="POST" && path=="/speech/synthesize"{return tts::synthesize(state,&v)}if method=="POST" && path=="/prompts/optimize"{return optimize_prompt(state,&v)}if method=="POST" && ["/generations/image","/generations/video","/generations/scene-video","/generations/tts","/generations/asr","/episodes/merge"].contains(&path.as_str()){return tracked_generation(state,&path,&v)}if method=="POST" && path=="/media/create-svg"{return svg::create(state,&v)}if method=="POST" && path=="/media/thumbnail" {return thumbnails::get(state,&v)}if method=="POST" && path=="/media/video-frame" {return video_frame(state,&v)}if method=="POST" && path=="/tasks/resume-video"{return resume_video_job(state,&v)}if method=="POST" && path=="/generations/clip-preview"{return scene_generation::clip_preview(state,&v)}if method=="POST" && path=="/generations/scene-preview"{return scene_generation::scene_preview(state,&v)}let _lock=state.guard.lock().map_err(|_|"本地数据锁不可用")?;match(method.as_str(),path.as_str()){("POST","/project/changes")=>snapshot_changes(state,&strv(&v,"id")?,&v["revisions"]),
("POST","/projects/migrate")=>project_backup::relocate(state,&v),
("POST","/app/settings/load")=>app_settings::load(state),
("POST","/app/settings/save")=>app_settings::save(state,&v),
("POST","/projects/backup")=>project_backup::command(state,&v,false),
("POST","/projects/restore")=>project_backup::command(state,&v,true),
("POST","/editor/delete")=>editor::delete_project(state,&v),
("POST","/media/list")=>catalog::list(&db(state,&project_id(&v)?)?,&v),
("POST","/media/usage")=>Ok(json!({"items":catalog::usages(&db(state,&project_id(&v)?)?,intv(&v,"id")?)?})),
("POST","/media/restore")=>{catalog::restore(&mut db(state,&project_id(&v)?)?,intv(&v,"id")?)?;Ok(json!({"ok":true}))},
("POST","/media/purge")=>{let pid=project_id(&v)?;catalog::purge(&mut db(state,&pid)?,Path::new(&strv(&project(state,&pid)?,"path")?),intv(&v,"id")?)?;Ok(json!({"ok":true}))},
("POST","/storage/scan")=>{let pid=project_id(&v)?;catalog::disk_scan(&db(state,&pid)?,Path::new(&strv(&project(state,&pid)?,"path")?))},
("POST","/storage/cleanup")=>{let pid=project_id(&v)?;catalog::cleanup(&db(state,&pid)?,Path::new(&strv(&project(state,&pid)?,"path")?),&v)},
("GET","/tasks")|("POST","/tasks")=>list_jobs(state,&v),("POST","/scripts/load")=>script_command(state,&v,"load"),("POST","/scripts/save")=>script_command(state,&v,"save"),("POST","/scripts/publish")=>script_command(state,&v,"publish"),("POST","/media/rename")=>manage_media(state,&v,false),("POST","/media/delete")=>manage_media(state,&v,true),("POST","/clips/delete")=>{db(state,&project_id(&v)?)?.execute("DELETE FROM clips WHERE id=?",[intv(&v,"id")?]).map_err(|e|e.to_string())?;Ok(json!({"ok":true}))},("POST","/clips/delete-video")=>delete_clip_video(state,&v),("GET","/projects")=>Ok(Value::Array(registry(&state)?)),("POST","/project")=>snapshot(&state,v.get("id").and_then(Value::as_str).ok_or("缺少项目 ID")?),("POST","/projects")=>create_project(&state,&v),("POST","/projects/open")=>open_project(&state,&v),("POST","/media/import")=>import_media(&state,&v),("POST","/media/pose-reference")=>import_pose_reference(&state,&v),("POST","/media/export")=>export_media(&state,&v),("POST","/generations/image")=>generate_image(&state,&v),("POST","/generations/video")=>generate_video(&state,&v),("POST","/assets")=>insert_role(&state,&v),("POST","/assets/update")=>update_role(&state,&v),("POST","/assets/delete")=>delete_role(&state,&v),("POST","/assets/audio/save")=>manage_role_audio(state,&v,false),("POST","/assets/audio/delete")=>manage_role_audio(state,&v,true),("POST","/assets/media/add")=>add_asset_media(&state,&v),("POST","/assets/media/rename")=>rename_asset_media(state,&v),("POST","/assets/media/delete")=>delete_asset_media(&state,&v),("POST","/episodes")=>insert_episode(&state,&v),("POST","/episodes/update")=>update_episode(&state,&v),("POST","/episodes/reorder")=>reorder_episodes(&state,&v),("POST","/episodes/delete")=>delete_episode(&state,&v),("POST","/clips")=>insert_clip(&state,&v),("POST","/clips/duplicate")=>duplicate_clip(&state,&v),("POST","/clips/update")=>update_clip(&state,&v),("POST","/scenes")=>scenes::create(state,&v),("POST","/scenes/duplicate")=>scenes::duplicate(state,&v),("POST","/scenes/update")=>scenes::update(state,&v),("POST","/scenes/delete")=>scenes::delete(state,&v),("POST","/scenes/ungroup")=>scenes::ungroup(state,&v),("POST","/scenes/merge")=>scenes::merge(state,&v),("POST","/scenes/reorder")=>scenes::reorder(state,&v),("POST","/scenes/select-video")=>scenes::select_video(state,&v),("POST","/scenes/delete-video")=>scenes::delete_video(state,&v),("POST","/clips/reorder")=>reorder_clips(&state,&v),("POST","/clips/select-video")=>select_clip_video(&state,&v),("POST","/episodes/merge")=>merge_episode(&state,&v),("POST","/prompts")=>insert_prompt(&state,&v),("POST","/prompts/update")=>update_prompt(&state,&v),("POST","/settings")=>save_settings(&state,&v),_=>Err(format!("未实现的本地命令：{method} {path}"))} }

#[cfg(test)]
mod task_project_tests {
 use super::*;
 #[test]
 fn tasks_only_include_requested_project() {
  let root=std::env::temp_dir().join(format!("spielberg-task-test-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let first=create_project(&state,&json!({"name":"First"})).unwrap();
  let second=create_project(&state,&json!({"name":"Second"})).unwrap();
  for p in [&first,&second] {
   let c=db(&state,p["id"].as_str().unwrap()).unwrap();
   c.execute("INSERT INTO background_jobs(operation,status,prompt,created_at,updated_at) VALUES('image','completed','','1','1')",[]).unwrap();
  }
  for p in [&first,&second] {
   let page=list_jobs(&state,&json!({"project_id":p["id"],"status":"all","limit":20})).unwrap();
   let items=page["items"].as_array().unwrap();
   assert_eq!(items.len(),1);
   assert_eq!(items[0]["project_id"],p["id"]);
   assert_eq!(page["has_more"],false);
  }
  fs::remove_dir_all(root).unwrap();
 }
}

#[cfg(test)]
mod merge_output_size_tests {
 use super::*;
 #[test]
 fn merging_keeps_the_requested_768p_output_and_audio() {
  let root=std::env::temp_dir().join(format!("spielberg-merge-size-{}",Uuid::new_v4()));fs::create_dir_all(&root).unwrap();
  let input=root.join("input.mp4");let output=root.join("merged.mp4");
  let result=crate::background_command("/opt/homebrew/bin/ffmpeg").args(["-nostdin","-v","error","-f","lavfi","-i","color=c=red:s=64x64:r=24","-f","lavfi","-i","anullsrc=r=48000:cl=stereo","-t","0.25","-c:v","libx264","-c:a","aac","-pix_fmt","yuv420p"]).arg(&input).output().unwrap();
  assert!(result.status.success(),"{}",String::from_utf8_lossy(&result.stderr));
  let paths=vec![input.to_string_lossy().into_owned();2];
  merge_video_files(&paths,&output,1344,768).unwrap();
  let probe=crate::background_command("/opt/homebrew/bin/ffprobe").args(["-v","error","-show_streams","-of","json"]).arg(&output).output().unwrap();
  let info:Value=serde_json::from_slice(&probe.stdout).unwrap();let streams=info["streams"].as_array().unwrap();
  let video=streams.iter().find(|s|s["codec_type"]=="video").unwrap();assert_eq!(video["width"],1344);assert_eq!(video["height"],768);
  assert!(streams.iter().any(|s|s["codec_type"]=="audio"));
  assert!(merge_video_files(&paths,&root.join("invalid.mp4"),1343,768).is_err());
  fs::remove_dir_all(root).unwrap();
 }
}

#[cfg(test)]
mod standalone_video_tests {
 use super::*;
 #[test]
 fn video_generation_accepts_no_clip_and_still_validates_supplied_clip() {
  let root=std::env::temp_dir().join(format!("spielberg-video-tab-test-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let project=create_project(&state,&json!({"name":"Standalone video"})).unwrap();
  let mut payload=json!({"project_id":project["id"],"prompt":"A moving camera","operation":"t2v"});
  // Reaching service configuration proves an empty project needs no clip.
  let error=generate_video(&state,&payload).unwrap_err();
  assert!(error.contains("配置视频生成"),"{error}");
  payload["clip_id"]=json!(999);
  assert_eq!(generate_video(&state,&payload).unwrap_err(),"片段不存在");
  payload["clip_id"]=Value::Null;
  payload["video_mode"]=json!("fl2v");
  assert_eq!(generate_video(&state,&payload).unwrap_err(),"请选择首帧");
  payload["video_mode"]=json!("i2v");
  assert_eq!(generate_video(&state,&payload).unwrap_err(),"全能参考至少需要一种参考素材（图片、视频或音频）");
  fs::remove_dir_all(root).unwrap();
 }
}

#[cfg(test)]
mod pose_reference_tests {
 use super::*;
 #[test]
 fn screenshot_import_registers_asset_and_rejects_invalid_data() {
  let root=std::env::temp_dir().join(format!("spielberg-pose-test-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let project=create_project(&state,&json!({"name":"Pose fixture"})).unwrap();
  let pid=project["id"].as_str().unwrap();
  let png="iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aY9sAAAAASUVORK5CYII=";
  let saved=import_pose_reference(&state,&json!({"project_id":pid,"data_url":format!("data:image/png;base64,{png}")})).unwrap();
  assert_eq!(fs::read(saved["path"].as_str().unwrap()).unwrap(),base64::engine::general_purpose::STANDARD.decode(png).unwrap());
  let connection=db(&state,pid).unwrap();
  assert_eq!(media(&connection,saved["id"].as_i64()).unwrap()["kind"],"image");
  for invalid in ["data:image/jpeg;base64,AA==","data:image/png;base64,AA==","data:image/png;base64,!!!!"] {
   assert!(import_pose_reference(&state,&json!({"project_id":pid,"data_url":invalid})).is_err());
  }
  let count:i64=connection.query_row("SELECT COUNT(*) FROM media",[],|row|row.get(0)).unwrap();assert_eq!(count,1);
  drop(connection);fs::remove_dir_all(root).unwrap();
 }
}

#[cfg(test)]
mod native_video_tests {
 use super::*;
 #[test]
 fn failed_submission_records_transport_error_in_generation_history(){
  use std::io::{Read,Write};
  let root=std::env::temp_dir().join(format!("spielberg-transport-test-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let project=create_project(&state,&json!({"name":"Transport fixture"})).unwrap();let pid=project["id"].as_str().unwrap();
  let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();
  let server=std::thread::spawn(move||{
   let (mut stream,_)=listener.accept().unwrap();stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
   let mut buffer=[0u8;4096];let n=stream.read(&mut buffer).unwrap();assert!(String::from_utf8_lossy(&buffer[..n]).starts_with("GET /health "));
   // Close the listener before submission so no generation can be accepted.
   drop(listener);
   let body=r#"{"native_video":{}}"#;
   write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
  });
  let c=db(&state,pid).unwrap();let url=format!("http://{address}/v1/generations/t2v");
  let error=generate_comfy_video(&state,&c,pid,&json!({}),"t2v","test",&url,"").unwrap_err();
  server.join().unwrap();
  assert!(error.contains("；"),"underlying cause missing: {error}");
  let (status,saved):(String,String)=c.query_row("SELECT status,error FROM generations ORDER BY id DESC LIMIT 1",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
  assert_eq!(status,"failed");assert_eq!(saved,error);
  drop(c);fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn ref2v_posts_optional_base64_media_and_reuses_legacy_settings(){
  use std::io::{Read,Write};
  let root=std::env::temp_dir().join(format!("spielberg-ref2v-test-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let project=create_project(&state,&json!({"name":"References"})).unwrap();let pid=project["id"].as_str().unwrap();
  let mut ids=Vec::new();
  for (name,bytes,kind) in [("image.png",b"image".as_slice(),"image"),("video.mp4",b"video".as_slice(),"video"),("audio.wav",b"audio".as_slice(),"audio")]{
   let path=root.join(name);fs::write(&path,bytes).unwrap();
   let item=import_media(&state,&json!({"project_id":pid,"source_path":path})).unwrap();assert_eq!(item["kind"],kind);ids.push(item["id"].as_i64().unwrap());
  }
  for selected in [vec![0],vec![1],vec![2],vec![0,1,2]]{
   let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();
   let server=std::thread::spawn(move||{
    let mut captured=Value::Null;
    for index in 0..2{
     let (mut stream,_)=listener.accept().unwrap();stream.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
     let mut bytes=Vec::new();let mut buffer=[0u8;4096];
     let (header_end,length)=loop{let n=stream.read(&mut buffer).unwrap();assert!(n>0);bytes.extend_from_slice(&buffer[..n]);if let Some(end)=bytes.windows(4).position(|w|w==b"\r\n\r\n"){let header=String::from_utf8_lossy(&bytes[..end]);let length=header.lines().find_map(|line|line.to_ascii_lowercase().strip_prefix("content-length:").map(|v|v.trim().parse::<usize>().unwrap())).unwrap_or(0);break(end+4,length)}};
     while bytes.len()<header_end+length{let n=stream.read(&mut buffer).unwrap();assert!(n>0);bytes.extend_from_slice(&buffer[..n]);}
     let header=String::from_utf8_lossy(&bytes[..header_end]);
     let (status,response)=if index==0{assert!(header.starts_with("GET /health "));("200 OK",r#"{"native_video":{}}"#)}else{assert!(header.starts_with("POST /v1/generations/ref2v "));captured=serde_json::from_slice(&bytes[header_end..header_end+length]).unwrap();("400 Bad Request",r#"{"error":"fixture stops before generation"}"#)};
     write!(stream,"HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",status,response.len(),response).unwrap();
    }captured
   });
   save_settings(&state,&json!({"project_id":pid,"settings":{"i2v":{"url":format!("http://{address}/v1/generations/i2v")}}})).unwrap();
   let mut payload=json!({"project_id":pid,"video_mode":"i2v","prompt":"References","image_media_ids":[],"duration":5});
   for index in &selected{payload[["image_media_ids","reference_video_media_ids","reference_audio_media_ids"][*index]]=json!([ids[*index]]);}
   let error=generate_video(&state,&payload).unwrap_err();assert!(error.contains("fixture stops before generation"),"{error}");
   let body=server.join().unwrap();assert!(body.get("mode").is_none());assert!(body.get("start_image").is_none());
   for (index,field) in ["reference_images","reference_videos","reference_audios"].iter().enumerate(){if selected.contains(&index){let expected=base64::engine::general_purpose::STANDARD.encode([b"image".as_slice(),b"video".as_slice(),b"audio".as_slice()][index]);assert_eq!(body[*field],json!([expected]));}else{assert!(body.get(*field).is_none());}}
  }
  let invalid=json!({"project_id":pid,"video_mode":"i2v","prompt":"test","reference_audio_media_ids":[ids[0]]});assert!(generate_video(&state,&invalid).unwrap_err().contains("类型不符"));
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn native_image_modes_use_separate_contracts(){
  let url="http://localhost:8001/v1/generations/i2v";
  let input=json!({"prompt":"test","reference_images":["first"],"mode":"reference","frames":124});
  let (endpoint,body)=native_video_request(url,&input,true).unwrap();
  assert_eq!(endpoint,"http://localhost:8001/v1/generations/ref2v");assert_eq!(body["reference_images"],json!(["first"]));assert!(body.get("mode").is_none());
  let (endpoint,body)=native_video_request(url,&input,false).unwrap();
  assert_eq!(endpoint,url);assert_eq!(body["start_image"],"first");assert!(body.get("reference_images").is_none());
  let (endpoint,body)=native_video_request(url,&json!({"reference_images":["first","second"]}),false).unwrap();
  assert_eq!(endpoint,url);assert_eq!(body["reference_images"].as_array().unwrap().len(),2);
  assert_eq!(input["mode"],"reference");
 }
}

#[cfg(test)]
mod script_edit_tests {
 use super::*;
 #[test]
 fn insert_clip_before_and_after_preserves_order() {
  let root=std::env::temp_dir().join(format!("spielberg-insert-test-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let project=create_project(&state,&json!({"name":"Insert fixture"})).unwrap();let pid=project["id"].as_str().unwrap();
  let ep=insert_episode(&state,&json!({"project_id":pid,"title":"Episode"})).unwrap();
  let first=insert_clip(&state,&json!({"project_id":pid,"episode_id":ep["id"],"title":"first"})).unwrap();
  let last=insert_clip(&state,&json!({"project_id":pid,"episode_id":ep["id"],"title":"last"})).unwrap();
  let before=insert_clip(&state,&json!({"project_id":pid,"episode_id":ep["id"],"title":"before","anchor_clip_id":first["id"],"position":"before"})).unwrap();
  let after=insert_clip(&state,&json!({"project_id":pid,"episode_id":ep["id"],"title":"after","anchor_clip_id":first["id"],"position":"after"})).unwrap();
  let c=db(&state,pid).unwrap();let mut q=c.prepare("SELECT id,sort_order FROM clips ORDER BY sort_order,id").unwrap();
  let rows=q.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
  assert_eq!(rows,vec![(before["id"].as_i64().unwrap(),0),(first["id"].as_i64().unwrap(),1),(after["id"].as_i64().unwrap(),2),(last["id"].as_i64().unwrap(),3)]);
  assert!(insert_clip(&state,&json!({"project_id":pid,"episode_id":ep["id"],"title":"invalid","anchor_clip_id":99999,"position":"before"})).is_err());
  drop(q);drop(c);fs::remove_dir_all(root).unwrap();
 }

 #[test]
 fn duplicate_clip_preserves_content_without_videos() {
  let root=std::env::temp_dir().join(format!("spielberg-copy-test-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let project=create_project(&state,&json!({"name":"Copy fixture"})).unwrap();let pid=project["id"].as_str().unwrap();
  let ep=insert_episode(&state,&json!({"project_id":pid,"title":"Episode"})).unwrap();
  let source=insert_clip(&state,&json!({"project_id":pid,"episode_id":ep["id"],"title":"片段 1","description":"Description","prompt":"Prompt"})).unwrap();let id=source["id"].as_i64().unwrap();
  let c=db(&state,pid).unwrap();
  for kind in ["image","video","video"] {c.execute("INSERT INTO media(name,path,kind,created_at) VALUES(?,?,?,?)",params![kind,kind,kind,now()]).unwrap();}
  c.execute("UPDATE clips SET first_media_id=1,last_media_id=1,reference_media_id=1,video_media_id=3 WHERE id=?",[id]).unwrap();
  attach_clip_video(&c,id,2).unwrap();attach_clip_video(&c,id,3).unwrap();
  c.execute("INSERT INTO clip_options VALUES(?,?)",params![id,r#"{"duration":10,"reference_media_ids":[1]}"#]).unwrap();
  c.execute("INSERT INTO clip_scripts VALUES(?,?)",params![id,r#"{"description":"Script"}"#]).unwrap();drop(c);
  let copy=duplicate_clip(&state,&json!({"project_id":pid,"id":id})).unwrap();let copied=copy["id"].as_i64().unwrap();assert_ne!(id,copied);
  let saved=snapshot(&state,pid).unwrap();let clips=saved["episodes"][0]["clips"].as_array().unwrap();assert_eq!(clips.len(),2);
  for key in ["description","prompt","first_media_id","last_media_id","reference_media_id","generation_options","script"] {assert_eq!(clips[0][key],clips[1][key],"{key}");}
  assert_eq!(clips[1]["title"],"片段 1（副本）");assert_eq!(clips[1]["sort_order"],1);
  assert!(clips[1]["video_media_id"].is_null());assert!(clips[1]["video_media"].is_null());
  let c=db(&state,pid).unwrap();assert_eq!(clip_videos(&c,id).unwrap().len(),2);assert!(clip_videos(&c,copied).unwrap().is_empty());assert_eq!(clips[0]["video_media_id"],3);
  assert!(duplicate_clip(&state,&json!({"project_id":pid,"id":-1})).is_err());
  fs::remove_dir_all(root).unwrap();
 }

 #[test]
 fn clip_prompt_is_persisted_and_optional_updates_preserve_it() {
  let root=std::env::temp_dir().join(format!("spielberg-prompt-test-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let project=create_project(&state,&json!({"name":"Prompt fixture"})).unwrap();let pid=project["id"].as_str().unwrap();
  let ep=insert_episode(&state,&json!({"project_id":pid,"title":"Episode"})).unwrap();
  let clip=insert_clip(&state,&json!({"project_id":pid,"episode_id":ep["id"],"title":"Scene","description":"Manual","prompt":"Generated"})).unwrap();
  assert_eq!(clip["prompt"],"Generated");
  let mut update=json!({"project_id":pid,"id":clip["id"],"title":"Scene","description":"Manual edit"});
  update_clip(&state,&update).unwrap();
  assert_eq!(snapshot(&state,pid).unwrap()["episodes"][0]["clips"][0]["prompt"],"Generated");
  let before=snapshot(&state,pid).unwrap();
  update["prompt"]=json!("Optimized video prompt");update_clip(&state,&update).unwrap();
  let changes=snapshot_changes(&state,pid,&before["revisions"]).unwrap();
  assert_eq!(changes["episodes"][0]["clips"][0]["prompt"],"Optimized video prompt");
  let reopened=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  assert_eq!(snapshot(&reopened,pid).unwrap()["episodes"][0]["clips"][0]["prompt"],"Optimized video prompt");
  update["prompt"]=json!("");update_clip(&state,&update).unwrap();
  let saved=snapshot(&state,pid).unwrap();assert_eq!(saved["episodes"][0]["clips"][0]["prompt"],"");assert_eq!(saved["episodes"][0]["clips"][0]["description"],"Manual edit");
  fs::remove_dir_all(root).unwrap();
 }

 #[test]
 fn editing_preserves_assets_and_options_and_is_atomic() {
  let root=std::env::temp_dir().join(format!("spielberg-script-test-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let project=create_project(&state,&json!({"name":"Script fixture"})).unwrap();let pid=project["id"].as_str().unwrap();
  let draft=json!({"title":"Original","clips":[{"id":"a","mode":"fl2v","description":"One","first":"Start","last":"End","reference":"Ref"},{"id":"b","mode":"i2v","description":"Two","references":["Image one","Image two"]}]});
  script_command(&state,&json!({"project_id":pid,"draft":draft}),"save").unwrap();
  let published=script_command(&state,&json!({"project_id":pid,"draft":draft}),"publish").unwrap();let eid=published["episode_id"].as_i64().unwrap();
  assert_eq!(script_command(&state,&json!({"project_id":pid,"draft":draft}),"publish").unwrap()["episode_id"],eid);
  let c=db(&state,pid).unwrap();
  let ids={let mut q=c.prepare("SELECT id FROM clips WHERE episode_id=? ORDER BY sort_order").unwrap();q.query_map([eid],|r|r.get::<_,i64>(0)).unwrap().collect::<Result<Vec<_>,_>>().unwrap()};
  assert_eq!(clip_script(&c,ids[0]).unwrap()["first"],"Start");
  assert_eq!(clip_script(&c,ids[0]).unwrap()["references"],json!(["Ref"]));
  assert_eq!(clip_script(&c,ids[1]).unwrap()["references"],json!(["Image one","Image two"]));
  c.execute("INSERT INTO media(name,path,kind,created_at) VALUES('Asset','fixture.png','image','1')",[]).unwrap();let mid=c.last_insert_rowid();
  c.execute("UPDATE clips SET first_media_id=?,video_media_id=? WHERE id=?",params![mid,mid,ids[0]]).unwrap();
  c.execute("UPDATE episodes SET description='Keep description',cover_media_id=?,storyboard='{}' WHERE id=?",params![mid,eid]).unwrap();
  c.execute("UPDATE clip_options SET value=? WHERE clip_id=?",params![json!({"duration":12,"aspect_ratio":"9:16","reference_media_ids":[mid]}).to_string(),ids[0]]).unwrap();
  let edited=json!({"title":"Edited","clips":[{"id":"a","clip_id":ids[0],"mode":"i2v","description":"Updated","first":"Start","last":"End","reference":"New ref","references":["New ref","Second ref","Third ref"]},{"id":"c","mode":"fl2v","description":"Added"}]});
  let saved=script_command(&state,&json!({"project_id":pid,"episode_id":eid,"draft":edited}),"publish").unwrap();
  assert_eq!(saved["draft"]["clips"][0]["clip_id"],ids[0]);
  assert_eq!(clip_script(&c,ids[0]).unwrap()["references"],json!(["New ref","Second ref","Third ref"]));
  assert_eq!(clip_script(&c,ids[0]).unwrap()["reference"],"New ref");
  let asset:(i64,i64)=c.query_row("SELECT first_media_id,video_media_id FROM clips WHERE id=?",[ids[0]],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();assert_eq!(asset,(mid,mid));
  assert_eq!(c.query_row("SELECT COUNT(*) FROM clips WHERE id=?",[ids[1]],|r|r.get::<_,i64>(0)).unwrap(),0);
  let options:Value=serde_json::from_str(&c.query_row("SELECT value FROM clip_options WHERE clip_id=?",[ids[0]],|r|r.get::<_,String>(0)).unwrap()).unwrap();
  assert_eq!(options["video_mode"],"i2v");assert_eq!(options["duration"],12);assert_eq!(options["reference_media_ids"],json!([mid]));assert_eq!(options["first"],false);
  assert_eq!(c.query_row("SELECT description FROM episodes WHERE id=?",[eid],|r|r.get::<_,String>(0)).unwrap(),"Keep description");
  assert_eq!(script_command(&state,&json!({"project_id":pid}),"load").unwrap(),draft);
  assert_eq!(script_command(&state,&json!({"project_id":pid,"episode_id":eid}),"load").unwrap(),saved["draft"]);
  script_command(&state,&json!({"project_id":pid,"episode_id":eid,"draft":saved["draft"]}),"publish").unwrap();
  assert_eq!(c.query_row("SELECT COUNT(*) FROM clips WHERE episode_id=?",[eid],|r|r.get::<_,i64>(0)).unwrap(),2);
  let other=insert_episode(&state,&json!({"project_id":pid,"title":"Other"})).unwrap();
  let alien=insert_clip(&state,&json!({"project_id":pid,"episode_id":other["id"],"title":"Foreign"})).unwrap();
  let bad=json!({"title":"Should roll back","clips":[{"clip_id":ids[0],"description":"Should roll back"},{"clip_id":alien["id"],"description":"Foreign"}]});
  assert!(script_command(&state,&json!({"project_id":pid,"episode_id":eid,"draft":bad}),"publish").is_err());
  assert_eq!(c.query_row("SELECT title FROM episodes WHERE id=?",[eid],|r|r.get::<_,String>(0)).unwrap(),"Edited");
  assert_eq!(c.query_row("SELECT description FROM clips WHERE id=?",[ids[0]],|r|r.get::<_,String>(0)).unwrap(),"Updated");
  drop(c);fs::remove_dir_all(root).unwrap();
 }
}

#[cfg(test)]
mod role_image_name_tests {
 use super::*;
 #[test]
 fn role_image_names_are_local_to_each_asset() {
  let root=std::env::temp_dir().join(format!("spielberg-role-name-test-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let project=create_project(&state,&json!({"name":"Naming"})).unwrap();
  let pid=project["id"].as_str().unwrap();
  let role=insert_role(&state,&json!({"project_id":pid,"name":"Hero"})).unwrap();
  let other=insert_role(&state,&json!({"project_id":pid,"name":"Other"})).unwrap();
  let c=db(&state,pid).unwrap();
  c.execute("INSERT INTO media(id,name,path,kind,created_at) VALUES(1,'original.png','/original.png','image','1')",[]).unwrap();
  let mut request=json!({"project_id":pid,"asset_id":role["id"],"media_id":1,"name":"   "});
  assert!(add_asset_media(&state,&request).is_err());
  assert_eq!(c.query_row("SELECT COUNT(*) FROM asset_media",[],|r|r.get::<_,i64>(0)).unwrap(),0);
  request["asset_id"]=json!(999);request["name"]=json!("Front");
  assert!(add_asset_media(&state,&request).is_err());
  assert_eq!(media(&c,Some(1)).unwrap()["name"],"original.png");
  request["asset_id"]=role["id"].clone();request["name"]=json!("  正面  ");
  let before=catalog::revisions(&c).unwrap();
  add_asset_media(&state,&request).unwrap();
  let result=media(&c,Some(1)).unwrap();
  assert_eq!(result["name"],"original.png");assert_eq!(result["path"],"/original.png");
  assert_eq!(c.query_row("SELECT COUNT(*) FROM asset_media",[],|r|r.get::<_,i64>(0)).unwrap(),1);
  assert_eq!(asset_images(&c,role["id"].as_i64().unwrap(),None).unwrap()[0]["name"],"正面");
  assert!(rest::action(&state,"/assets/media/rename",json!({"project_id":pid,"asset_id":other["id"],"media_id":1,"name":"Unlinked"})).is_err());
  add_asset_media(&state,&json!({"project_id":pid,"asset_id":other["id"],"media_id":1})).unwrap();

  request["name"]=json!("  侧面  ");
  rest::action(&state,"/assets/media/rename",request).unwrap();
  let changed=snapshot_changes(&state,pid,&before).unwrap();
  assert_eq!(changed["assets"][0]["images"][0]["name"],"original.png");
  assert_eq!(changed["assets"][1]["images"][0]["name"],"侧面");
  assert!(changed.get("media").is_none());
  let from_rest=rest::crud(&state,"GET",&format!("projects/{pid}/assets/{}",role["id"]),json!({})).unwrap();
  assert_eq!(from_rest["images"],changed["assets"][1]["images"]);
  let after=catalog::revisions(&c).unwrap();
  assert!(after["assets"].as_i64().unwrap()>before["assets"].as_i64().unwrap());
  assert_eq!(after["media"],before["media"]);
  drop(c);fs::remove_dir_all(root).unwrap();
 }

 #[test]
 fn migration_backfills_and_renames_image_links_without_losing_reference_names() {
  let c=Connection::open_in_memory().unwrap();
  migrate_to(&c,17).unwrap();
  c.execute_batch("INSERT INTO media(id,name,path,kind,created_at) VALUES(1,'旧名称','/original.png','image','1');
      INSERT INTO assets(id,name,design_media_id,created_at) VALUES(1,'主图资产',1,'1'),(2,'参考图资产',NULL,'1');
      INSERT INTO role_media(role_id,media_id) VALUES(2,1);").unwrap();
  migrate_to(&c,18).unwrap();
  c.execute("UPDATE role_media SET name='自定义参考图' WHERE role_id=2 AND media_id=1",[]).unwrap();
  migrate(&c).unwrap();
  migrate(&c).unwrap();
  assert!(c.prepare("SELECT 1 FROM role_media").is_err());
  assert_eq!(asset_images(&c,2,None).unwrap()[0]["name"],"自定义参考图");
  assert_eq!(catalog::usages(&c,1).unwrap().len(),2);
  c.execute_batch("DROP VIEW asset_usage;").unwrap();
  catalog::install(&c).unwrap();
  assert_eq!(catalog::usages(&c,1).unwrap().len(),2);
  c.execute_batch("UPDATE media SET name='素材库新名称' WHERE id=1;
      UPDATE assets SET design_media_id=1 WHERE id=2;
      INSERT INTO assets(id,name,design_media_id,created_at) VALUES(3,'新主图资产',1,'1');").unwrap();
  assert_eq!(asset_images(&c,1,Some(1)).unwrap()[0]["name"],"旧名称");
  assert_eq!(asset_images(&c,2,Some(1)).unwrap()[0]["name"],"自定义参考图");
  assert_eq!(asset_images(&c,3,Some(1)).unwrap()[0]["name"],"素材库新名称");
  assert_eq!(c.query_row("SELECT COUNT(*) FROM asset_media",[],|r|r.get::<_,i64>(0)).unwrap(),3);
  let before=catalog::revisions(&c).unwrap()["assets"].as_i64().unwrap();
  c.execute("UPDATE asset_media SET name='新参考名' WHERE asset_id=2 AND media_id=1",[]).unwrap();
  assert_eq!(catalog::revisions(&c).unwrap()["assets"],before+1);
  c.execute("DELETE FROM assets WHERE id=2",[]).unwrap();
  assert_eq!(c.query_row("SELECT COUNT(*) FROM asset_media",[],|r|r.get::<_,i64>(0)).unwrap(),2);
  assert!(!c.prepare("PRAGMA foreign_key_check").unwrap().exists([]).unwrap());
 }
}

// Avoid console windows when the desktop app invokes media tools.
fn background_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let command = std::process::Command::new(program);
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        let mut command = command;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        command
    };
    command
}

#[cfg(test)]
mod role_audio_tests {
 use super::*;
 #[test]
 fn audio_references_are_limited_to_people_and_creatures_without_deleting_legacy_data(){
  let root=std::env::temp_dir().join(format!("spielberg-audio-categories-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let project=create_project(&state,&json!({"name":"Audio categories"})).unwrap();let pid=project["id"].as_str().unwrap();
  let c=db(&state,pid).unwrap();
  c.execute("INSERT INTO media(id,name,path,kind,created_at) VALUES(1,'voice.wav','/voice.wav','audio','1')",[]).unwrap();
  for category in ["person","creature","location","object","vehicle","other"] {
   let role=insert_role(&state,&json!({"project_id":pid,"name":category,"category":category})).unwrap();let rid=role["id"].as_i64().unwrap();
   let request=json!({"project_id":pid,"asset_id":rid,"media_id":1,"name":"Reference"});
   if matches!(category,"person"|"creature") {manage_role_audio(&state,&request,false).unwrap();}
   else {
    assert!(manage_role_audio(&state,&request,false).unwrap_err().contains("仅人物和生物"));
    // Older references survive a category change and can still be unlinked.
    c.execute("INSERT INTO role_audio(role_id,media_id,name) VALUES(?,1,'Legacy')",[rid]).unwrap();
    update_role(&state,&json!({"project_id":pid,"id":rid,"name":category,"description":"Updated"})).unwrap();
    assert_eq!(role_audios(&c,rid).unwrap().len(),1);
    manage_role_audio(&state,&request,true).unwrap();
    assert!(role_audios(&c,rid).unwrap().is_empty());
   }
   assert!(media(&c,Some(1)).is_some());
  }
  drop(c);fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn multiple_named_audio_references_survive_reload_and_migration(){
  let root=std::env::temp_dir().join(format!("spielberg-role-audio-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let pid="legacy-audio";
  let path=root.join(pid);
  fs::create_dir_all(&path).unwrap();
  save_registry(&state,&[json!({"id":pid,"name":"Audio","path":path})]).unwrap();
  let c=storage::open_database(&path).unwrap();
  migrate_to(&c,12).unwrap();
  c.execute("INSERT INTO roles(name,created_at) VALUES('Hero','1')",[]).unwrap();
  let rid=c.last_insert_rowid();
  c.execute_batch("INSERT INTO media(id,name,path,kind,created_at) VALUES(1,'one.wav','/one.wav','audio','1'),(2,'two.mp3','/two.mp3','audio','2'),(3,'image.png','/image.png','image','3');").unwrap();
  // Simulate opening an existing project before audio references were introduced.
  c.execute_batch("DROP TABLE role_audio;").unwrap();drop(c);
  for (id,name) in [(1,"平静"),(2,"激动")] {manage_role_audio(&state,&json!({"project_id":pid,"asset_id":rid,"media_id":id,"name":name}),false).unwrap();}
  let c=db(&state,pid).unwrap();assert_eq!(role_audios(&c,rid).unwrap().len(),2);
  assert!(manage_role_audio(&state,&json!({"project_id":pid,"asset_id":rid,"media_id":3,"name":"图片"}),false).is_err());
  assert!(manage_role_audio(&state,&json!({"project_id":pid,"asset_id":rid,"media_id":1,"name":" "}),false).is_err());
  let before=catalog::revisions(&c).unwrap();
  manage_role_audio(&state,&json!({"project_id":pid,"asset_id":rid,"media_id":1,"name":"低语"}),false).unwrap();
  assert_eq!(media(&c,Some(1)).unwrap()["name"],"one.wav");
  assert!(catalog::revisions(&c).unwrap()["assets"].as_i64().unwrap()>before["assets"].as_i64().unwrap());
  assert_eq!(c.query_row("SELECT COUNT(*) FROM asset_usage WHERE media_id=1 AND kind='role'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
  let snap=snapshot(&state,pid).unwrap();assert_eq!(snap["assets"][0]["audios"].as_array().unwrap().len(),2);
  manage_role_audio(&state,&json!({"project_id":pid,"asset_id":rid,"media_id":1}),true).unwrap();
  assert_eq!(role_audios(&c,rid).unwrap().len(),1);assert!(media(&c,Some(1)).is_some());
  drop(c);fs::remove_dir_all(root).unwrap();
 }
}

#[cfg(test)]
mod role_enablement_tests {
 use super::*;
 #[test]
 fn legacy_roles_default_to_enabled() {
  let c=Connection::open_in_memory().unwrap();
  c.execute_batch("CREATE TABLE roles(id INTEGER PRIMARY KEY,name TEXT); INSERT INTO roles VALUES(1,'原角色'); CREATE TABLE revisions(section TEXT PRIMARY KEY,version INTEGER); INSERT INTO revisions VALUES('roles',3); PRAGMA user_version=13;").unwrap();
  migrate_to(&c,16).unwrap();migrate_to(&c,16).unwrap();
  assert!(c.query_row("SELECT enabled FROM assets WHERE id=1",[],|r|r.get::<_,bool>(0)).unwrap());
  assert_eq!(catalog::revisions(&c).unwrap()["assets"],5);
  assert_eq!(c.query_row("PRAGMA user_version",[],|r|r.get::<_,i64>(0)).unwrap(),16);
 }
 #[test]
 fn role_status_survives_partial_updates_reload_and_snapshot_changes() {
  let root=std::env::temp_dir().join(format!("spielberg-role-enabled-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let project=create_project(&state,&json!({"name":"Role status fixture"})).unwrap();let pid=project["id"].as_str().unwrap();
  let collection=format!("projects/{pid}/assets");
  let role=rest::crud(&state,"POST",&collection,json!({"name":"主角"})).unwrap();
  assert_eq!(role["enabled"],true);
  let path=format!("{collection}/{}",role["id"]);
  let before=snapshot(&state,pid).unwrap();
  let disabled=rest::crud(&state,"PATCH",&path,json!({"enabled":false})).unwrap();
  assert_eq!(disabled["enabled"],false);assert_eq!(disabled["name"],"主角");
  let changes=snapshot_changes(&state,pid,&before["revisions"]).unwrap();
  assert_eq!(changes["assets"][0]["enabled"],false);
  assert_eq!(rest::crud(&state,"PATCH",&path,json!({"description":"新描述"})).unwrap()["enabled"],false);
  let reopened=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  assert_eq!(snapshot(&reopened,pid).unwrap()["assets"][0]["enabled"],false);
  assert_eq!(rest::crud(&reopened,"GET",&collection,json!({})).unwrap()[0]["enabled"],false);
  for invalid in [json!(0),json!("false"),Value::Null] {
   assert!(rest::crud(&state,"PATCH",&path,json!({"enabled":invalid})).is_err());
   assert!(rest::crud(&state,"POST",&collection,json!({"name":"无效角色","enabled":invalid})).is_err());
  }
  assert_eq!(rest::crud(&state,"PATCH",&path,json!({"enabled":true})).unwrap()["enabled"],true);
  assert_eq!(rest::crud(&state,"POST",&collection,json!({"name":"配角","enabled":false})).unwrap()["enabled"],false);
  fs::remove_dir_all(root).unwrap();
 }
}

#[cfg(test)]
mod creative_asset_categories_tests {
 use super::*;
 #[test]
 fn categories_roundtrip_and_invalid_values_are_rejected() {
  let root=std::env::temp_dir().join(format!("spielberg-asset-categories-{}",Uuid::new_v4()));
  storage::initialize_root(&root).unwrap();
  let state=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  let project=create_project(&state,&json!({"name":"Categories fixture"})).unwrap();let pid=project["id"].as_str().unwrap();
  let collection=format!("projects/{pid}/assets");
  let default=rest::crud(&state,"POST",&collection,json!({"name":"Existing person"})).unwrap();
  assert_eq!(default["category"],"person");
  let path=format!("{collection}/{}",default["id"]);
  let before=snapshot(&state,pid).unwrap();
  for category in ["person","location","object","creature","vehicle","other"] {
   let created=rest::crud(&state,"POST",&collection,json!({"name":category,"category":category,"enabled":false})).unwrap();
   assert_eq!(created["category"],category);assert_eq!(created["enabled"],false);
   let updated=rest::crud(&state,"PATCH",&path,json!({"category":category})).unwrap();
   assert_eq!(updated["category"],category);assert_eq!(updated["name"],"Existing person");
  }
  assert!(snapshot_changes(&state,pid,&before["revisions"]).unwrap().get("assets").is_some());
  let edited=rest::crud(&state,"PATCH",&path,json!({"description":"Kept description","enabled":false})).unwrap();
  assert_eq!(edited["category"],"other");
  for category in [Value::Null,json!(1),json!(false),json!(""),json!("invalid"),json!("人物")] {
   assert!(rest::crud(&state,"POST",&collection,json!({"name":"Invalid","category":category})).is_err());
   assert!(rest::crud(&state,"PATCH",&path,json!({"category":category})).is_err());
  }
  let reopened=AppState{root:root.clone(),guard:std::sync::Arc::new(Mutex::new(()))};
  assert_eq!(rest::crud(&reopened,"GET",&path,json!({})).unwrap(),edited);
  let snap=snapshot(&reopened,pid).unwrap();
  let roles=snap["assets"].as_array().unwrap();assert_eq!(roles.len(),7);
  for role in roles { assert!(role["category"].is_string()); }
  let original=roles.iter().find(|role|role["id"]==default["id"]).unwrap();
  assert_eq!(original["category"],"other");assert_eq!(original["enabled"],false);
  assert_eq!(original["description"],"Kept description");
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn legacy_assets_keep_status_and_image_links_when_defaulting_to_people() {
  let c=Connection::open_in_memory().unwrap();
  c.execute_batch("CREATE TABLE roles(id INTEGER PRIMARY KEY,name TEXT,enabled INTEGER,design_media_id INTEGER); INSERT INTO roles VALUES(1,'旧角色',0,7); CREATE TABLE role_media(role_id INTEGER,media_id INTEGER); INSERT INTO role_media VALUES(1,7); CREATE TABLE revisions(section TEXT PRIMARY KEY,version INTEGER); INSERT INTO revisions VALUES('roles',3); PRAGMA user_version=14;").unwrap();
  migrate_to(&c,16).unwrap();migrate_to(&c,16).unwrap();
  let saved=c.query_row("SELECT name,enabled,design_media_id,category FROM assets WHERE id=1",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?,r.get::<_,i64>(2)?,r.get::<_,String>(3)?))).unwrap();
  assert_eq!(saved,("旧角色".into(),false,7,"person".into()));
  assert_eq!(c.query_row("SELECT media_id FROM role_media WHERE role_id=1",[],|r|r.get::<_,i64>(0)).unwrap(),7);
  assert_eq!(catalog::revisions(&c).unwrap()["assets"],4);
 }
}

#[cfg(test)]
mod h3_models_tests;
