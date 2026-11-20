import type { Snapshot } from "../core";
import { MediaPickerDialog } from "./MediaPickerDialog";

export function AssetImagePicker({ visible, label, value, data, onSelect, onClose, busy }: {
  visible: boolean;
  label: string;
  value: number | null;
  data: Snapshot;
  onSelect: (id: number) => void;
  onClose: () => void;
  busy?: boolean;
}) {
  return <MediaPickerDialog visible={visible} kind="image" title={`为${label}从素材库选择图片`}
    sources={[{ id: "library", label: "素材库", empty: "素材库中暂无图片", items: data.media }]}
    searchLabel="搜索图片素材名称" selectedIds={value === null ? [] : [value]}
    busy={busy} onClose={onClose} onSelect={media => onSelect(media.id)} />;
}
