import type { Asset, Media } from "../core";
import { MediaPickerDialog } from "./MediaPickerDialog";
import { assetImagePickerSource } from "./generation/image-picker-sources";

export function RoleImagePicker({ visible, title, roles, selectedIds, onSelect, onClose, multiple = false }: {
  visible: boolean;
  title: string;
  roles: Asset[];
  selectedIds: number[];
  onSelect: (media: Media) => void;
  onClose: () => void;
  multiple?: boolean;
}) {
  return <MediaPickerDialog visible={visible} kind="image" title={title} sources={[assetImagePickerSource(roles, true)]}
    searchLabel="搜索资产图片" multiple={multiple} selectedIds={selectedIds} onClose={onClose} onSelect={onSelect}
    getChoiceLabel={(media, selected, group) => `${multiple && selected ? "取消选择资产图片" : "选择资产图片"} ${group?.name} · ${media.name}`} />;
}
