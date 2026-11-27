import { jsonRequest, request, download } from "./transport";
import { downloadName, releaseFile, selectedFile } from "./platform";
const resourceFields: Record<string, string[]> = {
  assets: ["name", "description", "enabled", "category", "design_media_id"],
  episodes: ["title", "description", "cover_media_id", "final_video_media_id", "storyboard"],
  scenes: ["title", "description", "episode_id", "shared_prompt", "reference_media_ids", "reference_audio_media_ids", "generation_mode", "generation_options", "clip_ids"],
  clips: ["creation_mode", "prompt", "title", "description", "episode_id", "scene_id", "first_media_id", "last_media_id", "reference_media_id", "generation_options"],
  screenplays: ["title", "content", "format", "episode_id"],
  prompts: ["name", "content", "category"],
  projects: ["name", "outline", "agents_md", "documents", "timelines"], media: ["name"],
};
type Payload = Record<string, any>;
function fields(resource: string, data: Payload) {
  return Object.fromEntries(resourceFields[resource].filter(key => data[key] !== undefined).map(key => [key, data[key]]));
}
const projectPath = (projectId: string, resource: string) => `/api/v1/projects/${encodeURIComponent(projectId)}/${resource}`;
function query(data: Payload) {
  const q = new URLSearchParams();
  for (const [key, value] of Object.entries(data)) if (value !== undefined && value !== null) q.set(key, String(value));
  return q.toString();
}
/** UI service adapter. All data travels over HTTP; CRUD uses resource URLs and HTTP verbs. */
export async function api<T>(path: string, options: RequestInit = {}): Promise<T> {
  const data: Payload = options.body ? JSON.parse(String(options.body)) : {};
  const method = options.method || "GET";
  if (path === "/projects" && method === "GET") return jsonRequest<T>("/api/v1/projects", "GET");
  if (path === "/projects" && method === "POST") return jsonRequest<T>("/api/v1/projects", "POST", { name: data.name, directory: data.directory });
  if (path === "/media/list") {
    const { project_id, ...filters } = data;
    return jsonRequest<T>(`${projectPath(project_id, "media")}?${query(filters)}`, "GET");
  }
  if (path === "/media/batch-delete") {
    return jsonRequest<T>(projectPath(data.project_id, "media"), "DELETE", { ids: data.ids });
  }
  if (path === "/media/import") {
    const file = selectedFile(data.source_path);
    if (file) {
      const result = await request<T>(`${projectPath(data.project_id, "media/upload")}?${query({ name: file.name, asset_id: data.asset_id })}`, { method: "POST", body: file });
      releaseFile(data.source_path); return result;
    }
  }
  if (path === "/media/export") {
    const name = downloadName(data.destination_path);
    if (name !== null) {
      // Resolve the resource first so missing/deleted media errors reach the UI.
      await jsonRequest(projectPath(data.project_id, `media/${data.media_id}`), "GET");
      download(`${projectPath(data.project_id, `media/${data.media_id}/content`)}?download=1`, name);
      return { path: name } as T;
    }
  }
  if (path === "/projects/backup") {
    const name = downloadName(data.path);
    if (name !== null) {
      const result = await jsonRequest<{ url: string }>(projectPath(data.project_id, "backup"), "POST", { include_api_keys: data.include_api_keys });
      download(result.url, name); return { path: name } as T;
    }
  }
  if (path === "/projects/restore") {
    const file = selectedFile(data.path);
    if (file) {
      const result = await request<T>("/api/v1/projects/restore-upload", { method: "POST", body: file });
      releaseFile(data.path); return result;
    }
  }
  const parts = path.split("/").filter(Boolean);
  const resource = parts[0];
  const operation = parts[1];
  if (resourceFields[resource] && (parts.length === 1 && method === "POST" || parts.length === 2 && ["update", "rename", "delete"].includes(operation))) {
    if (["scenes", "clips", "screenplays"].includes(resource) && !operation && method === "POST") {
      const { episode_id, ...values } = fields(resource, data);
      if (!episode_id) throw new Error("创建场景、片段或剧本需要 episode_id");
      const placement = resource === "scenes" ? { anchor_scene_id: data.anchor_scene_id, position: data.position }
        : resource === "clips" ? { anchor_clip_id: data.anchor_clip_id, position: data.position } : {};
      return jsonRequest<T>(`${projectPath(data.project_id, `episodes/${encodeURIComponent(episode_id)}/${resource}`)}`, "POST", { ...values, ...placement });
    }
    const root = resource === "projects" ? "/api/v1/projects" : projectPath(data.project_id, resource);
    if (!operation) return jsonRequest<T>(root, "POST", fields(resource, data));
    const item = `${root}/${encodeURIComponent(data.id)}`;
    if (operation === "delete") {
      return jsonRequest<T>(resource === "projects" && data.delete_from_disk === true ? `${item}?delete_from_disk=true` : item, "DELETE");
    }
    return jsonRequest<T>(item, "PATCH", fields(resource, data));
  }
  if (path === "/tasks" && method === "GET") {
    const result = await jsonRequest<{ items: unknown[] }>("/api/v1/actions/tasks", "POST", {});
    return result.items as T;
  }
  return jsonRequest<T>(`/api/v1/actions${path}`, "POST", data);
}
export const post = <T,>(path: string, data?: unknown) => api<T>(path, { method: "POST", body: JSON.stringify(data || {}) });

/** Upload browser or clipboard files through the media endpoint. */
export function uploadMedia<T>(projectId: string, file: File): Promise<T> {
  return request<T>(`${projectPath(projectId, "media/upload")}?${query({ name: file.name })}`, { method: "POST", body: file });
}
