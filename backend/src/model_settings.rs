use super::*;
use std::cmp::Reverse;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write};
use std::time::SystemTime;

const FILE_NAME: &str = "models.json";
const CHANNEL_KINDS: [&str; 5] = ["llm", "image", "video", "tts", "asr"];

pub(super) fn load(s: &AppState) -> Result<Value, String> {
    let bytes = match fs::read(s.root.join(FILE_NAME)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(json!({})),
        Err(error) => return Err(format!("读取工作室模型配置失败：{error}")),
    };
    let settings: Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("读取工作室模型配置失败：{error}"))?;
    if !settings.is_object() {
        return Err("工作室模型配置必须是 JSON 对象".into());
    }
    Ok(settings)
}

pub(super) fn save(s: &AppState, settings: &Value) -> Result<(), String> {
    if !settings.is_object() {
        return Err("工作室模型配置必须是 JSON 对象".into());
    }
    generation_channels::validate_settings(settings)?;
    write(s, settings, false)
}

fn write(s: &AppState, settings: &Value, seed: bool) -> Result<(), String> {
    let destination = s.root.join(FILE_NAME);
    let temporary = s.root.join(format!(".models-{}.tmp", Uuid::new_v4()));
    let bytes = serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut file = options.open(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        if seed {
            // Publish the seed only if another process hasn't configured the workspace.
            match fs::hard_link(&temporary, &destination) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
                result => result,
            }
        } else {
            fs::rename(&temporary, &destination)
        }
    })();
    let _ = fs::remove_file(temporary);
    result.map_err(|error| format!("保存工作室模型配置失败：{error}"))
}

pub(super) fn revision(settings: &Value, project_revision: &Value) -> u64 {
    let mut hasher = DefaultHasher::new();
    project_revision.as_u64().hash(&mut hasher);
    settings.to_string().hash(&mut hasher);
    // JSON numbers round-trip through JavaScript without losing precision here.
    hasher.finish() & ((1 << 53) - 1)
}

fn legacy_database(project_dir: &Path) -> Option<PathBuf> {
    ["spielberg.sqlite", "manju.sqlite"]
        .into_iter()
        .map(|name| project_dir.join(name))
        .find(|path| path.is_file())
}

fn modified(database: &Path) -> Option<SystemTime> {
    [
        database.to_path_buf(),
        database.with_extension("sqlite-wal"),
    ]
    .into_iter()
    .filter_map(|file| file.metadata().ok()?.modified().ok())
    .max()
}

fn has_current_channels(settings: &Value) -> bool {
    CHANNEL_KINDS.iter().any(|kind| {
        settings[kind]["channels"]
            .as_array()
            .is_some_and(|channels| !channels.is_empty())
    })
}

fn legacy_settings(database: &Path) -> Result<Option<Value>, String> {
    storage::ensure_downloaded(database).map_err(|error| error.to_string())?;
    let connection =
        Connection::open_with_flags(database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|error| error.to_string())?;
    legacy_from_connection(&connection)
}

pub(super) fn legacy_from_connection(connection: &Connection) -> Result<Option<Value>, String> {
    let raw: Option<String> = connection
        .query_row("SELECT value FROM settings WHERE key='models'", [], |row| {
            row.get(0)
        })
        .optional()
        .map_err(|error| error.to_string())?;
    let Some(settings) = raw.and_then(|raw| serde_json::from_str::<Value>(&raw).ok()) else {
        return Ok(None);
    };
    let Some(kinds) = settings.as_object() else {
        return Ok(None);
    };
    let configured = has_current_channels(&settings)
        || kinds.values().any(|kind| {
            ["base_url", "url", "api_key", "model"].iter().any(|key| {
                kind[key]
                    .as_str()
                    .is_some_and(|value| !value.trim().is_empty())
            })
        });
    Ok(
        (configured && generation_channels::validate_settings(&settings).is_ok())
            .then_some(settings),
    )
}

pub(super) fn migrate(s: &AppState) -> Result<(), String> {
    if s.root.join(FILE_NAME).exists() {
        return Ok(());
    }
    let mut candidates: Vec<_> = registry(s)?
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let database = legacy_database(Path::new(item["path"].as_str()?))?;
            Some((modified(&database), index, database))
        })
        .collect();
    // Older registries store display labels for updated_at, so use DB/WAL timestamps.
    candidates.sort_unstable_by_key(|(modified, index, _)| Reverse((*modified, *index)));
    let mut legacy = None;
    for (_, _, database) in candidates {
        match legacy_settings(&database) {
            Ok(Some(settings)) if has_current_channels(&settings) => {
                return write(s, &settings, true);
            }
            Ok(Some(settings)) if legacy.is_none() => legacy = Some(settings),
            Ok(Some(_)) => {}
            Ok(None) => {}
            Err(error) => eprintln!(
                "跳过无法读取模型配置的旧项目 {}：{error}",
                database.display()
            ),
        }
    }
    if let Some(settings) = legacy {
        write(s, &settings, true)?;
    }
    Ok(())
}

pub(super) fn seed_from_project(s: &AppState, project_dir: &Path) -> Result<(), String> {
    if s.root.join(FILE_NAME).exists() {
        return Ok(());
    }
    if let Some(database) = legacy_database(project_dir) {
        if let Some(settings) = legacy_settings(&database)? {
            write(s, &settings, true)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_explicit_channels_over_newer_flattened_settings() {
        let root =
            std::env::temp_dir().join(format!("spielberg-model-precedence-{}", Uuid::new_v4()));
        storage::initialize_root(&root).unwrap();
        let state = AppState {
            root: root.clone(),
            guard: Default::default(),
        };
        let modern = json!({"llm":{"channels":[{"id":"chosen","name":"Chosen","provider":"openai",
            "models":[{"id":"chat","name":"Chat","profile":"openai-chat"}]}]}});
        let legacy = json!({"llm":{"url":"https://legacy.example/v1","model":"older-chat"}});
        for (name, settings, seconds) in [("Modern", &modern, 1_000), ("Legacy", &legacy, 2_000)] {
            let item = create_project(&state, &json!({"name":name})).unwrap();
            let connection = db(&state, item["id"].as_str().unwrap()).unwrap();
            connection
                .execute(
                    "INSERT INTO settings VALUES('models',?)",
                    [settings.to_string()],
                )
                .unwrap();
            drop(connection);
            let database = Path::new(item["path"].as_str().unwrap()).join("spielberg.sqlite");
            let modified = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
            fs::File::open(database)
                .unwrap()
                .set_modified(modified)
                .unwrap();
        }

        migrate(&state).unwrap();
        assert_eq!(load(&state).unwrap(), modern);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn migrates_valid_legacy_models_and_shares_future_updates_across_projects() {
        let root =
            std::env::temp_dir().join(format!("spielberg-model-settings-{}", Uuid::new_v4()));
        storage::initialize_root(&root).unwrap();
        let state = AppState {
            root: root.clone(),
            guard: Default::default(),
        };
        let first = create_project(&state, &json!({"name":"First"})).unwrap();
        let second = create_project(&state, &json!({"name":"Second"})).unwrap();
        let first_id = first["id"].as_str().unwrap();
        let second_id = second["id"].as_str().unwrap();
        let legacy = json!({"llm":{"url":"https://legacy.example/v1","model":"old-chat"}});
        db(&state, first_id)
            .unwrap()
            .execute(
                "INSERT INTO settings VALUES('models',?)",
                [legacy.to_string()],
            )
            .unwrap();
        let empty = json!({"llm":{"channels":[]}});
        db(&state, second_id)
            .unwrap()
            .execute(
                "INSERT INTO settings VALUES('models',?)",
                [empty.to_string()],
            )
            .unwrap();

        migrate(&state).unwrap();
        assert_eq!(load(&state).unwrap(), legacy);
        let before = snapshot(&state, second_id).unwrap();
        assert_eq!(
            before["settings"]["llm"]["channels"][0]["models"][0]["id"],
            "old-chat"
        );

        let updated = json!({"llm":{"url":"https://shared.example/v1","model":"shared-chat"}});
        save_settings(
            &state,
            &json!({"project_id": first_id, "settings": updated}),
        )
        .unwrap();
        migrate(&state).unwrap();
        seed_from_project(&state, Path::new(first["path"].as_str().unwrap())).unwrap();
        let changes = snapshot_changes(&state, second_id, &before["revisions"]).unwrap();
        assert_eq!(
            changes["settings"]["llm"]["channels"][0]["models"][0]["id"],
            "shared-chat"
        );
        assert_ne!(
            changes["revisions"]["settings"],
            before["revisions"]["settings"]
        );
        assert!(snapshot_changes(&state, second_id, &changes["revisions"])
            .unwrap()
            .get("settings")
            .is_none());
        assert_eq!(
            db(&state, first_id)
                .unwrap()
                .query_row("SELECT value FROM settings WHERE key='models'", [], |row| {
                    row.get::<_, String>(0)
                })
                .unwrap(),
            legacy.to_string()
        );

        fs::remove_dir_all(root).unwrap();
    }
}
