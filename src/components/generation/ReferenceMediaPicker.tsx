import { Button, Message } from "@arco-design/web-react";
import { Film, FolderOpen, Music2, Play, Upload, Users, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { uploadMedia } from "../../api";
import { assetCategoryLabel, supportsAudioReferences } from "../../asset-categories";
import AssetThumbnail from "../../AssetThumbnail";
import { imageUrl, type Asset, type Media } from "../../core";
import { MediaPickerDialog, type MediaPickerSource } from "../MediaPickerDialog";
import { VideoPreviewModal } from "../VideoPreviewModal";
import { ReferenceSourceMenu } from "./ReferenceSourceMenu";
import "./reference-media-picker.css";

type ReferenceKind = "video" | "audio";
type ReferenceSource = "library" | "assets";
const referenceLabel = (kind: ReferenceKind) => kind === "video" ? "视频" : "音频";
const MAX_REFERENCES = 3;

export function ReferenceMediaPicker({ projectId, media, assets = [], videoIds = [], audioIds = [], onChange, reload, disabled, onUploading, shared = false }: {
  projectId: string;
  media: Media[];
  assets?: Asset[];
  videoIds?: number[];
  audioIds?: number[];
  onChange: (kind: ReferenceKind, ids: number[]) => void;
  reload: () => void | Promise<void>;
  disabled?: boolean;
  shared?: boolean;
  onUploading?: (busy: boolean) => void;
}) {
  const [uploaded, setUploaded] = useState<Media[]>([]);
  const [uploading, setUploading] = useState<ReferenceKind | null>(null);
  const [picker, setPicker] = useState<{ kind: ReferenceKind; source: ReferenceSource } | null>(null);
  const [preview, setPreview] = useState<Media | null>(null);
  const inProgress = useRef(false);
  const inputs = useRef<Partial<Record<ReferenceKind, HTMLInputElement | null>>>({});
  const limit = shared ? Infinity : MAX_REFERENCES;
  const countLabel = (count: number) => shared ? count : `${count} / ${limit}`;
  const locked = disabled || !!uploading;
  const library = [...media, ...uploaded.filter(item => !media.some(m => m.id === item.id))];
  const audioAssets = assets.filter(asset => supportsAudioReferences(asset.category));
  // Asset audio names are aliases. Keep the library's file name when available,
  // but allow saved asset references to render even before the media refresh.
  const available = new Map([...audioAssets.flatMap(asset => asset.audios || []), ...library].map(item => [item.id, item]));
  useEffect(() => { setUploaded([]); setPicker(null); setPreview(null); }, [projectId]);
  const idsFor = (kind: ReferenceKind) => kind === "video" ? videoIds : audioIds;
  const openPicker = (kind: ReferenceKind, source: ReferenceSource) => setPicker({ kind, source });
  const toggle = (kind: ReferenceKind, id: number) => {
    if (locked) return;
    const ids = idsFor(kind);
    if (ids.includes(id)) onChange(kind, ids.filter(value => value !== id));
    else if (ids.length < limit) onChange(kind, [...ids, id]);
    else Message.warning(`最多选择 ${MAX_REFERENCES} 个参考${referenceLabel(kind)}`);
  };
  const upload = async (kind: ReferenceKind, files: File[]) => {
    if (disabled || inProgress.current || !files.length) return;
    const ids = [...idsFor(kind)];
    if (ids.length + files.length > limit) return void Message.warning(`最多选择 ${MAX_REFERENCES} 个参考${referenceLabel(kind)}`);
    inProgress.current = true; setUploading(kind); onUploading?.(true);
    try {
      for (const file of files) {
        const item = await uploadMedia<Media>(projectId, file);
        if (item.kind !== kind) throw new Error("上传素材类型不符");
        setUploaded(items => [...items, item]);
        ids.push(item.id); onChange(kind, [...ids]);
      }
    } catch (error) { Message.error(`参考素材上传失败：${String(error)}`); }
    finally {
      try { await reload(); } catch (error) { Message.error(`刷新素材失败：${String(error)}`); }
      inProgress.current = false; setUploading(null); onUploading?.(false);
    }
  };
  const videoThumbnail = (item: Media) => <button type="button" className="reference-media-thumbnail" aria-label={`预览参考视频 ${item.name}`} onClick={() => setPreview(item)}>
    <AssetThumbnail media={item} projectId={projectId} /><span className="reference-media-play"><Play size={15} fill="currentColor" /></span>
  </button>;
  const sourcesFor = (kind: ReferenceKind): MediaPickerSource[] => {
    const label = referenceLabel(kind);
    const sources: MediaPickerSource[] = [{
      id: "library",
      label: "素材库",
      items: library.filter(item => item.kind === kind),
      empty: `素材库中暂无${label}，可从本地上传`,
      searchPlaceholder: `搜索${label}素材名称`,
    }];
    if (kind === "audio") sources.push({
      id: "assets",
      label: "资产库",
      empty: "暂无可用音频，请先在人物或生物资产中添加音频参考",
      searchPlaceholder: "搜索资产名称或音频名称",
      groups: audioAssets.map(asset => ({
        id: asset.id,
        name: asset.name,
        tag: assetCategoryLabel(asset.category),
        items: (asset.audios || []).filter(item => item.kind === "audio"),
      })),
    });
    return sources;
  };

  return <div className="reference-media-picker">
    <div className="reference-media-panels">
      {(["video", "audio"] as const).map(kind => {
        const label = referenceLabel(kind), title = `${shared ? "共享" : ""}参考${label}`, ids = idsFor(kind), Icon = kind === "video" ? Film : Music2;
        return <section key={`${projectId}:${kind}`} className="reference-media-panel" aria-label={title}>
          <div className="reference-media-heading">
            <div className="reference-media-title"><Icon size={15} /><h3>{title}</h3><span className="reference-media-count">{countLabel(ids.length)}</span></div>
            <ReferenceSourceMenu label={`添加参考${label}`} disabled={locked} loading={uploading === kind} items={[
              { label: "从素材库选择", icon: <FolderOpen size={15} />, onClick: () => openPicker(kind, "library") },
              ...(kind === "audio" ? [{ label: "从资产库选择", icon: <Users size={15} />, onClick: () => openPicker(kind, "assets") }] : []),
              { label: `上传参考${label}`, icon: <Upload size={15} />, disabled: ids.length >= limit, onClick: () => inputs.current[kind]?.click() },
            ]} />
            <input ref={element => { inputs.current[kind] = element; }} hidden type="file" multiple disabled={locked} aria-label={`上传参考${label}`} accept={kind === "video" ? ".mp4,.mov,.webm,.mkv" : ".mp3,.wav,.m4a,.aac,.ogg,.flac"}
              onChange={event => { const files = Array.from(event.target.files || []); event.target.value = ""; void upload(kind, files); }} />
          </div>
          {ids.length ? <div className="reference-media-selected">{ids.map(id => {
            const item = available.get(id), name = item?.name || `素材 ${id}（不可用）`;
            return <article key={id} className={`reference-media-selected-item is-${kind}`} data-media-id={id}>
              {kind === "video" && item && videoThumbnail(item)}
              <div className="reference-media-item-detail"><span className="reference-media-name" title={name}>{name}</span>{kind === "video" && item && <span className="reference-media-hint">点击预览</span>}</div>
              <Button className="reference-media-remove" type="text" size="mini" disabled={locked} icon={<X size={14} />} aria-label={`移除参考${label} ${name}`} onClick={() => onChange(kind, ids.filter(value => value !== id))} />
              {kind === "audio" && item && <audio src={imageUrl(item)} controls preload="none" aria-label={`试听 ${name}`} />}
            </article>;
          })}</div> : <button type="button" className="reference-media-empty" disabled={locked} onClick={() => openPicker(kind, "library")}>
            <Icon size={20} /><span>添加{kind === "video" ? "动作或镜头" : "音色或声音"}参考<small>{kind === "audio" ? "素材库 / 资产库 / 本地上传" : "素材库 / 本地上传"} · 可选</small></span>
          </button>}
        </section>;
      })}
    </div>
    {!shared && <p className="reference-media-note">图片、视频、音频至少选择一种；视频、音频均为可选参考。</p>}
    {picker && <MediaPickerDialog visible kind={picker.kind} title={`选择参考${referenceLabel(picker.kind)}`}
      projectId={projectId} sources={sourcesFor(picker.kind)} initialSource={picker.source}
      multiple selectedIds={idsFor(picker.kind)} maxSelected={shared ? undefined : limit} busy={locked}
      onClose={() => setPicker(null)} onSelect={item => toggle(picker.kind, item.id)}
      searchLabel={`搜索参考${referenceLabel(picker.kind)}`}
      getChoiceLabel={(item, selected, group) =>
        `${selected ? "取消选择" : "选择"}参考${referenceLabel(picker.kind)} ${group ? `${group.name} · ` : ""}${item.name}`}
      onUpload={() => inputs.current[picker.kind]?.click()} />}
    <VideoPreviewModal media={preview} projectId={projectId} onClose={() => setPreview(null)} />
  </div>;
}
