use super::*;
use crate::rest::{ApiError, ApiResult};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;

const PENDING: &str = "pending_disk_deletion";
const RETRY_MESSAGE: &str = "项目正在从磁盘删除，请再次勾选「从磁盘删除」以完成操作";

#[derive(Serialize, Deserialize)]
struct PendingDeletion {
    source: PathBuf,
    token: String,
    isolated: bool,
}

impl PendingDeletion {
    fn staged_path(&self) -> Result<PathBuf, String> {
        let token = Uuid::parse_str(&self.token).map_err(|_| "无效的项目删除状态")?;
        let parent = self.source.parent().ok_or("无效的项目删除目录")?;
        Ok(parent.join(format!(".spielberg-delete-{token}")))
    }
}

pub(super) fn require_available(project: &Value) -> Result<(), String> {
    if project.get(PENDING).is_some() {
        return Err(RETRY_MESSAGE.into());
    }
    Ok(())
}

pub(super) fn require_not_staged(projects: &[Value], path: &Path, canonical: Option<&Path>) -> Result<(), String> {
    for project in projects {
        if let Some(record) = project.get(PENDING) {
            let pending: PendingDeletion = serde_json::from_value(record.clone()).map_err(|e| e.to_string())?;
            let staged = pending.staged_path()?;
            if path.starts_with(&staged) || canonical.is_some_and(|path| path.starts_with(&staged)) {
                return Err(RETRY_MESSAGE.into());
            }
        }
    }
    Ok(())
}

fn bad(message: &str) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, message.into())
}

fn io_error(action: &str, error: impl std::fmt::Display) -> ApiError {
    ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("{action}：{error}"))
}

fn checked_source(state: &AppState, projects: &[Value], index: usize) -> ApiResult<PathBuf> {
    let stored = projects[index]["path"].as_str().ok_or_else(|| bad("无效项目路径"))?;
    let stored = Path::new(stored);
    if !stored.is_absolute() {
        return Err(bad("从磁盘删除需要项目的绝对路径"));
    }
    // Remove trailing separators before inspecting the selected directory itself.
    let stored: PathBuf = stored.components().collect();
    let metadata = fs::symlink_metadata(&stored).map_err(|e| io_error("无法访问项目目录", e))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(bad("从磁盘删除需要实际的项目目录"));
    }
    let source = stored.canonicalize().map_err(|e| io_error("无法解析项目目录", e))?;
    let projects_directory = app_settings::projects_directory(state)?;
    let protected = [Some(state.root.clone()), Some(projects_directory), dirs::home_dir()];
    if source.parent().is_none() || protected.into_iter().flatten().any(|path| {
        path.starts_with(&source) || path.canonicalize().is_ok_and(|path| path.starts_with(&source))
    }) {
        return Err(bad("不能从磁盘删除包含应用数据、项目存储目录或用户主目录的文件夹"));
    }
    reject_project_overlap(&source, projects, index)?;
    if !storage::has_local_database(&source) {
        return Err(bad("项目目录中没有可安全删除的 Spielberg 项目数据库"));
    }
    Ok(source)
}

fn reject_project_overlap(target: &Path, projects: &[Value], index: usize) -> ApiResult<()> {
    let overlaps = |path: &Path| path.starts_with(target) || target.starts_with(path);
    if projects.iter().enumerate().any(|(other_index, other)| {
        other_index != index && other["path"].as_str().is_some_and(|path| {
            let path = Path::new(path);
            overlaps(path) || path.canonicalize().is_ok_and(|path| overlaps(&path))
        })
    }) {
        return Err(bad("待删除的目录与其他已登记的项目目录重叠，无法从磁盘删除"));
    }
    Ok(())
}

fn stage_exists(path: &Path) -> ApiResult<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => Ok(true),
        Ok(_) => Err(bad("待删除的项目目录已被替换，无法继续删除")),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(io_error("无法访问待删除的项目目录", error)),
    }
}

fn remember(state: &AppState, projects: &mut [Value], index: usize, pending: &PendingDeletion) -> ApiResult<()> {
    projects[index][PENDING] = serde_json::to_value(pending).map_err(|e| io_error("无法记录项目删除状态", e))?;
    save_registry(state, projects).map_err(|e| io_error("无法保存项目列表", e))
}

fn clear_pending(state: &AppState, projects: &mut [Value], index: usize) -> ApiResult<()> {
    if let Some(project) = projects[index].as_object_mut() {
        project.remove(PENDING);
    }
    save_registry(state, projects).map_err(|e| io_error("无法恢复项目列表", e))
}

// Called with the application data lock held.
pub(super) fn remove(state: &AppState, id: &str, value: &Value) -> ApiResult<Value> {
    let delete_from_disk = match value.get("delete_from_disk") {
        None => false,
        Some(Value::Bool(value)) => *value,
        _ => return Err(bad("delete_from_disk 必须为布尔值")),
    };
    let mut projects = registry(state)?;
    let index = projects.iter().position(|project| project["id"] == id)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "项目不存在".into()))?;
    if delete_from_disk {
        remove_directory(state, &mut projects, index)?;
    } else {
        require_available(&projects[index]).map_err(|message| ApiError(StatusCode::CONFLICT, message))?;
        catalog::no_running_jobs(&db(state, id)?)?;
    }
    projects.retain(|project| project["id"] != id);
    save_registry(state, &projects).map_err(|e| io_error("无法保存项目列表", e))?;
    Ok(json!({"deleted":true,"data_retained":!delete_from_disk}))
}

fn remove_directory(state: &AppState, projects: &mut [Value], index: usize) -> ApiResult<()> {
    let first_attempt = projects[index].get(PENDING).is_none();
    let mut pending: PendingDeletion = if let Some(record) = projects[index].get(PENDING) {
        serde_json::from_value(record.clone()).map_err(|e| io_error("无法读取项目删除状态", e))?
    } else {
        PendingDeletion {
            source: checked_source(state, projects, index)?,
            token: Uuid::new_v4().to_string(),
            isolated: false,
        }
    };
    let staged = pending.staged_path()?;
    let parent = staged.parent().ok_or_else(|| bad("无效的项目删除目录"))?;
    if parent.canonicalize().map_err(|e| io_error("无法访问项目的上级目录", e))? != parent {
        return Err(bad("项目的上级目录已变更，无法继续删除"));
    }
    let staged_exists = stage_exists(&staged)?;
    if first_attempt {
        if staged_exists {
            return Err(bad("待删除的项目目录已存在，请重试"));
        }
        catalog::no_running_jobs(&project_database(&pending.source)?)?;
        remember(state, projects, index, &pending)?;
        if let Err(error) = fs::rename(&pending.source, &staged) {
            clear_pending(state, projects, index)?;
            return Err(io_error("无法移出待删除的项目目录", error));
        }
    } else if !pending.isolated {
        if !staged_exists {
            // A restart before the rename leaves the original path ambiguous.
            // Clear the unfinished request and require a fresh confirmation.
            clear_pending(state, projects, index)?;
            return Err(ApiError(StatusCode::CONFLICT, "上一次删除未完成准备，请确认项目目录后重试".into()));
        }
        if !storage::has_local_database(&staged) {
            return Err(bad("待删除的目录缺少项目数据库，无法继续删除"));
        }
    }
    if !pending.isolated {
        // Record the successful rename before deleting files. A retry can then
        // finish cleanup without ever using a directory recreated at the old path.
        pending.isolated = true;
        remember(state, projects, index, &pending)?;
    }
    if stage_exists(&staged)? {
        reject_project_overlap(&staged, projects, index)?;
        fs::remove_dir_all(&staged).map_err(|e| io_error(RETRY_MESSAGE, e))?;
    }
    Ok(())
}
