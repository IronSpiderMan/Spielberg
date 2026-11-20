use rusqlite::Connection;
use std::{fs, io, path::Path};

// Historical names are kept only to discover existing installations.
const LEGACY_IDENTIFIER: &str = "com.manju.studio";
const LEGACY_DATABASE: &str = "manju.sqlite";
const DATABASE: &str = "spielberg.sqlite";

pub fn initialize_root(root: &Path) -> io::Result<()> {
    create_workspace(root)?;
    fs::create_dir_all(root.join("projects"))?;
    if let Some(parent) = root.parent() {
        import_registry(root, &parent.join(LEGACY_IDENTIFIER))?;
    }
    Ok(())
}

fn create_workspace(root: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(root)
}

fn import_registry(root: &Path, source: &Path) -> io::Result<()> {
    let registry = root.join("projects.json");
    let previous = source.join("projects.json");
    if !registry.exists() && previous.is_file() {
        let contents = fs::read(previous)?;
        serde_json::from_slice::<Vec<serde_json::Value>>(&contents).map_err(io::Error::other)?;
        // Keep registered project paths and media references intact.
        publish_import(&registry, &contents)?;
    }
    Ok(())
}

fn publish_import(destination: &Path, contents: &[u8]) -> io::Result<()> {
    let temporary = destination.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = fs::write(&temporary, contents).and_then(|_| {
        match fs::hard_link(&temporary, destination) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            other => other,
        }
    });
    let _ = fs::remove_file(temporary);
    result
}

fn copy_skill_tree(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = destination.join(entry.file_name());
        if kind.is_dir() {
            copy_skill_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

pub(super) fn import_legacy_workspace(root: &Path, previous: &Path, manju: &Path) -> io::Result<()> {
    create_workspace(root)?;
    import_registry(root, previous)?;
    import_registry(root, manju)?;

    let source = previous.join("app-settings.json");
    let destination = root.join("app-settings.json");
    if !destination.exists() && source.is_file() {
        publish_import(&destination, &fs::read(source)?)?;
    }

    let source = previous.join("skills");
    let destination = root.join("skills");
    if !destination.exists() && source.is_dir() {
        let staging = root.join(format!(".skills-import-{}", uuid::Uuid::new_v4()));
        let result = copy_skill_tree(&source, &staging).and_then(|_| {
            match fs::rename(&staging, &destination) {
                Err(_) if destination.is_dir() => Ok(()),
                other => other,
            }
        });
        let _ = fs::remove_dir_all(staging);
        result?;
    }
    Ok(())
}

pub fn is_project(path:&Path)->bool {path.join(DATABASE).is_file() || path.join(LEGACY_DATABASE).is_file()}

pub(super) fn has_local_database(path: &Path) -> bool {
    match fs::symlink_metadata(path.join(DATABASE)) {
        Ok(metadata) => metadata.is_file(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::symlink_metadata(path.join(LEGACY_DATABASE)).is_ok_and(|metadata| metadata.is_file())
        }
        Err(_) => false,
    }
}

// Opening a cloud placeholder can block inside SQLite's first pread, before its
// busy timeout applies. Inspect metadata without triggering a cloud download.
pub(super) fn ensure_downloaded(database: &Path) -> rusqlite::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        for suffix in ["", "-wal", "-journal", "-shm"] {
            let mut name = database.as_os_str().to_os_string();
            name.push(suffix);
            let path = std::path::PathBuf::from(name);
            if let Ok(metadata) = fs::metadata(&path) {
                check_downloaded_flags(&path, metadata.st_flags())
                    .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = database;
    Ok(())
}

#[cfg(target_os = "macos")]
fn check_downloaded_flags(path: &Path, flags: u32) -> io::Result<()> {
    const SF_DATALESS: u32 = 0x4000_0000;
    if flags & SF_DATALESS != 0 {
        return Err(io::Error::other(format!(
            "项目数据库尚未下载到本机：{}。请在 Finder 中对项目文件夹选择「立即下载」，完成后重试。", path.display()
        )));
    }
    Ok(())
}

pub fn open_database(project: &Path) -> rusqlite::Result<Connection> {
    let destination = project.join(DATABASE);
    let legacy = project.join(LEGACY_DATABASE);
    ensure_downloaded(&destination)?;
    if !destination.exists() && legacy.is_file() {
        ensure_downloaded(&legacy)?;
        let source = Connection::open(&legacy)?;
        source.busy_timeout(std::time::Duration::from_secs(10))?;
        // SQLite creates a consistent snapshot, including committed WAL data.
        // Keep the old database as a backup, and publish only a completed copy.
        let temporary = project.join(format!("spielberg-migration-{}.sqlite", uuid::Uuid::new_v4()));
        if let Err(error) = source.execute("VACUUM INTO ?1", [temporary.to_string_lossy().as_ref()]) {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        fs::rename(&temporary, &destination)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    }
    Connection::open(destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn rejects_cloud_placeholders_before_sqlite_reads_them() {
        for name in ["spielberg.sqlite", "manju.sqlite", "spielberg.sqlite-wal"] {
            let path = Path::new(name);
            let error = check_downloaded_flags(path, 0x4000_0020).unwrap_err().to_string();
            assert!(error.contains(name));
            assert!(error.contains("立即下载"));
            // Ordinary and locally compressed files remain usable.
            assert!(check_downloaded_flags(path, 0).is_ok());
            assert!(check_downloaded_flags(path, 0x20).is_ok());
        }
    }

    #[test]
    fn preserves_registry_paths_and_does_not_overwrite_new_registry() {
        let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let legacy = base.join(LEGACY_IDENTIFIER);
        let root = base.join("com.spielberg.studio");
        fs::create_dir_all(&legacy).unwrap();
        let contents = r#"[{"id":"existing","path":"/original/project"}]"#;
        fs::write(legacy.join("projects.json"), contents).unwrap();
        initialize_root(&root).unwrap();
        assert_eq!(fs::read_to_string(root.join("projects.json")).unwrap(), contents);
        fs::write(root.join("projects.json"), "[]").unwrap();
        initialize_root(&root).unwrap();
        assert_eq!(fs::read_to_string(root.join("projects.json")).unwrap(), "[]");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn imports_workspace_files_and_skills_without_moving_projects() {
        let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let old = base.join("legacy");
        let manju = base.join(LEGACY_IDENTIFIER);
        let root = base.join(".spielberg");
        let skill = "skills/custom/references";
        fs::create_dir_all(old.join(skill)).unwrap();
        fs::create_dir_all(&manju).unwrap();
        let registry = r#"[{"id":"existing","path":"/original/project"}]"#;
        let settings = r#"{"projects_directory":"/custom/projects","listener":{"host":"127.0.0.1","port":8089}}"#;
        fs::write(manju.join("projects.json"), registry).unwrap();
        fs::write(old.join("app-settings.json"), settings).unwrap();
        fs::write(old.join(skill).join("reference.md"), "reference").unwrap();
        fs::write(old.join("skills/.spielberg-builtin-skills.json"), "{}").unwrap();

        import_legacy_workspace(&root, &old, &manju).unwrap();
        initialize_root(&root).unwrap();
        assert_eq!(fs::read_to_string(root.join("projects.json")).unwrap(), registry);
        assert_eq!(fs::read_to_string(root.join("app-settings.json")).unwrap(), settings);
        assert_eq!(fs::read_to_string(root.join(skill).join("reference.md")).unwrap(), "reference");
        assert!(root.join("skills/.spielberg-builtin-skills.json").is_file());

        fs::write(root.join("app-settings.json"), "{}").unwrap();
        fs::write(root.join(skill).join("reference.md"), "updated").unwrap();
        import_legacy_workspace(&root, &old, &manju).unwrap();
        assert_eq!(fs::read_to_string(root.join("app-settings.json")).unwrap(), "{}");
        assert_eq!(fs::read_to_string(root.join(skill).join("reference.md")).unwrap(), "updated");
        assert!(old.join(skill).join("reference.md").is_file());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn migrates_wal_data_and_keeps_new_database_authoritative() {
        let project = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(&project).unwrap();
        let legacy = Connection::open(project.join(LEGACY_DATABASE)).unwrap();
        legacy.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE sample(value TEXT); INSERT INTO sample VALUES('saved');").unwrap();
        let current = open_database(&project).unwrap();
        assert_eq!(current.query_row("SELECT value FROM sample", [], |row| row.get::<_, String>(0)).unwrap(), "saved");
        current.execute("UPDATE sample SET value='updated'", []).unwrap();
        drop(current);
        let reopened = open_database(&project).unwrap();
        assert_eq!(reopened.query_row("SELECT value FROM sample", [], |row| row.get::<_, String>(0)).unwrap(), "updated");
        assert!(project.join(LEGACY_DATABASE).exists());
        drop(reopened);
        drop(legacy);
        fs::remove_dir_all(project).unwrap();
    }
}
