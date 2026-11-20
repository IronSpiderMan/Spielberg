import { assetCategoryLabel } from "../../asset-categories";
import type { Asset, Snapshot } from "../../core";
import type { MediaPickerSource } from "../MediaPickerDialog";

export function assetImagePickerSource(assets: Asset[], showPrimary = false): MediaPickerSource {
  return { id: "assets", label: "资产库", empty: "资产库中暂无图片", searchPlaceholder: "搜索资产名称或图片名称",
    groups: assets.map(asset => ({
      id: asset.id,
      name: asset.name,
      tag: assetCategoryLabel(asset.category),
      items: asset.images,
      primaryId: showPrimary ? asset.design_media_id : undefined,
    })) };
}

export function imagePickerSources(data: Pick<Snapshot, "media" | "assets">, showPrimary = false): MediaPickerSource[] {
  return [
    { id: "library", label: "素材库", items: data.media, empty: "素材库中暂无图片，可从本地上传" },
    assetImagePickerSource(data.assets, showPrimary),
  ];
}
