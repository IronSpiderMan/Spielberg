import { Button, Empty, Input, Modal, Tabs, Tag } from "@arco-design/web-react";
import { Check, Film, Image, Music2, Play, Search, Upload, ZoomIn } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import AssetThumbnail from "../AssetThumbnail";
import { imageUrl, type Media } from "../core";
import { ImagePreviewModal } from "./ImagePreviewModal";
import { VideoPreviewModal } from "./VideoPreviewModal";
import "./media-picker-dialog.css";

const mediaKinds = {
  image: { label: "图片", unit: "张", Icon: Image },
  video: { label: "视频", unit: "个", Icon: Film },
  audio: { label: "音频", unit: "段", Icon: Music2 },
};

type MediaPickerKind = keyof typeof mediaKinds;

export type MediaPickerGroup = {
  id: number;
  name: string;
  tag?: string;
  items: Media[];
  primaryId?: number | null;
};

export type MediaPickerSource = {
  id: string;
  label: string;
  empty: string;
  searchPlaceholder?: string;
} & ({ items: Media[] } | { groups: MediaPickerGroup[] });

export function MediaPickerModal({ visible, title, kind, busy, onClose, footer, children, compact }: {
  visible: boolean;
  title: string;
  kind: MediaPickerKind;
  busy?: boolean;
  onClose: () => void;
  footer: ReactNode;
  children: ReactNode;
  compact?: boolean;
}) {
  const { Icon } = mediaKinds[kind];
  return <Modal visible={visible} title={<span className="media-picker-title"><Icon size={18} aria-hidden="true" />{title}</span>}
    className={`media-picker-dialog${compact ? " is-compact" : ""}`}
    wrapClassName="media-picker-wrapper" onCancel={onClose} footer={footer} unmountOnExit
    closable={!busy} maskClosable={!busy} escToExit={!busy}>
    {children}
  </Modal>;
}

export function MediaPickerDialog({ visible, kind, title, projectId, sources, initialSource, multiple = false,
  selectedIds = [], includedIds = [], maxSelected, busy, onClose, onSelect, searchLabel, getChoiceLabel,
  onUpload, onAudioPlay }: {
  visible: boolean;
  kind: MediaPickerKind;
  title: string;
  projectId?: string;
  sources: MediaPickerSource[];
  initialSource?: string;
  multiple?: boolean;
  selectedIds?: number[];
  includedIds?: number[];
  maxSelected?: number;
  busy?: boolean;
  onClose: () => void;
  onSelect: (media: Media) => void;
  searchLabel?: string;
  getChoiceLabel?: (item: Media, selected: boolean, group?: MediaPickerGroup) => string;
  onUpload?: () => void;
  onAudioPlay?: (audio: HTMLAudioElement) => void;
}) {
  const [sourceId, setSourceId] = useState<string>();
  const [query, setQuery] = useState("");
  const [preview, setPreview] = useState<Media | null>(null);
  const audio = useRef<HTMLAudioElement | null>(null);
  const results = useRef<HTMLDivElement>(null);
  const { label, unit } = mediaKinds[kind];
  const activeSource = sources.find(source => source.id === (sourceId ?? initialSource)) ?? sources[0];
  const search = query.trim().toLocaleLowerCase();
  const countedIds = new Set([...selectedIds, ...includedIds]);
  const isFull = multiple && maxSelected !== undefined && countedIds.size >= maxSelected;

  useEffect(() => {
    if (visible) return;
    audio.current?.pause();
    setSourceId(undefined);
    setQuery("");
    setPreview(null);
  }, [visible]);
  useEffect(() => () => audio.current?.pause(), []);
  useEffect(() => {
    audio.current?.pause();
    if (results.current) results.current.scrollTop = 0;
  }, [activeSource?.id, query]);

  const matches = (item: Media, group?: MediaPickerGroup) => item.kind === kind &&
    `${group?.name ?? ""} ${group?.tag ?? ""} ${item.name}`.toLocaleLowerCase().includes(search);
  const groups = visible && activeSource && "groups" in activeSource
    ? activeSource.groups.map(group => ({ ...group, items: group.items.filter(item => matches(item, group)) })).filter(group => group.items.length)
    : [];
  const items = visible && activeSource && "items" in activeSource ? activeSource.items.filter(item => matches(item)) : [];
  const count = items.length + groups.reduce((total, group) => total + group.items.length, 0);
  const selectionDisabled = (item: Media) => !!busy || (isFull && !countedIds.has(item.id));
  const close = () => {
    if (busy) return;
    audio.current?.pause();
    onClose();
  };
  const select = (item: Media) => {
    if (selectionDisabled(item)) return;
    onSelect(item);
  };
  const card = (item: Media, group?: MediaPickerGroup) => {
    const selected = selectedIds.includes(item.id);
    const name = group?.primaryId === item.id ? `主图 · ${item.name}` : item.name;
    const qualifiedName = group ? `${group.name} · ${item.name}` : item.name;
    return <article className={`media-picker-card${selected ? " is-selected" : ""}`} key={item.id}>
      <button type="button" className="media-picker-card-select" disabled={selectionDisabled(item)} aria-pressed={selected}
        aria-label={getChoiceLabel?.(item, selected, group) ?? `${multiple && selected ? "取消选择" : "选择"}素材 ${qualifiedName}`}
        onClick={() => select(item)}>
        <span className="media-picker-thumbnail" aria-hidden="true">
          {kind === "image" && <img src={imageUrl(item)} alt="" loading="lazy" decoding="async" />}
          {kind === "video" && (projectId ? <AssetThumbnail media={item} projectId={projectId} /> : <Film size={32} />)}
          {kind === "audio" && <Music2 size={30} />}
        </span>
        <span className="media-picker-name" title={name}>{name}</span>
        {multiple && <span className="media-picker-check" aria-hidden="true">{selected && <Check size={14} />}</span>}
      </button>
      {kind === "audio" ? <audio className="media-picker-audio" src={imageUrl(item)} controls preload="none" aria-label={`试听 ${qualifiedName}`}
        onPlay={event => {
          if (audio.current !== event.currentTarget) audio.current?.pause();
          audio.current = event.currentTarget;
          onAudioPlay?.(event.currentTarget);
        }} />
        : <button type="button" className="media-picker-preview-button" disabled={busy}
          aria-label={kind === "image" ? `放大预览 ${item.name}` : `预览视频 ${item.name}`} onClick={() => setPreview(item)}>
          {kind === "image" ? <ZoomIn size={16} /> : <Play size={15} />}
        </button>}
    </article>;
  };
  const previewImages = kind === "image" && preview ? [...new Map([...items, ...groups.flatMap(group => group.items)]
    .map(item => [item.id, item])).values()] : [];

  return <>
    <MediaPickerModal visible={visible} title={title} kind={kind} busy={busy} onClose={close}
      footer={<div className="media-picker-footer">
        <span role="status">{multiple
          ? <>已选择 <strong>{countedIds.size}{maxSelected !== undefined && ` / ${maxSelected}`}</strong> {unit}{label}</>
          : "点击卡片选择"}</span>
        <div className="media-picker-actions">
          {onUpload && <Button icon={<Upload size={15} />} disabled={busy || isFull} onClick={onUpload}>本地上传</Button>}
          <Button type={multiple ? "primary" : "secondary"} disabled={busy} onClick={close}>{multiple ? "完成选择" : "关闭"}</Button>
        </div>
      </div>}>
      <Tabs activeTab={activeSource?.id} onChange={id => {
        setSourceId(id);
        setQuery("");
      }} className="media-picker-tabs">
        {sources.map(source => <Tabs.TabPane key={source.id} title={source.label} />)}
      </Tabs>
      <div className="media-picker-toolbar">
        <Input value={query} onChange={setQuery} allowClear prefix={<Search size={15} aria-hidden="true" />}
          aria-label={searchLabel ?? `搜索${label}素材名称`} placeholder={activeSource?.searchPlaceholder ?? `搜索${label}名称`} />
        <span role="status">{search ? "找到" : "共"} {count} {unit}{label}</span>
      </div>
      <div ref={results} className={`media-picker-results is-${kind}`} aria-label={`${label}素材`} aria-busy={busy}>
        {items.length > 0 && <div className="media-picker-grid">{items.map(item => card(item))}</div>}
        {groups.map(group => <section key={group.id} className="media-picker-group" aria-label={group.name}>
          <h3><span title={group.name}>{group.name}</span>{group.tag && <Tag size="small">{group.tag}</Tag>}</h3>
          <div className="media-picker-grid">{group.items.map(item => card(item, group))}</div>
        </section>)}
        {!count && <div className="media-picker-empty">
          <Empty description={search ? `没有匹配的${label}素材` : activeSource?.empty} />
          {search && <Button type="text" onClick={() => setQuery("")}>清除搜索</Button>}
        </div>}
      </div>
    </MediaPickerModal>
    {kind === "image" && <ImagePreviewModal visible={visible && !!preview} media={preview} images={previewImages}
      onMediaChange={setPreview} title="图片预览" onClose={() => setPreview(null)}
      footer={preview && <Button type="primary" disabled={selectionDisabled(preview)} onClick={() => { select(preview); setPreview(null); }}>
        {multiple && selectedIds.includes(preview.id) ? "取消选择此图片" : "选择此图片"}
      </Button>} />}
    {kind === "video" && <VideoPreviewModal visible={visible && !!preview} media={preview} projectId={projectId} onClose={() => setPreview(null)} />}
  </>;
}
