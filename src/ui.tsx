import type { ReactNode } from "react";
import { Button } from "@arco-design/web-react";
import { Clapperboard } from "lucide-react";
import type { Snapshot } from "./core";

export function pageBackButtonProps(destination?: string) {
  return {
    type: "text" as const,
    className: "page-back-button",
    title: destination ? `返回${destination}` : undefined,
    "aria-label": destination ? `返回${destination}` : "返回",
    children: <span><span aria-hidden="true">←</span> 返回</span>,
  };
}

export function PageBackButton({destination, disabled, onClick}: {
  destination?: string;
  disabled?: boolean;
  onClick: () => void;
}) {
  return <Button {...pageBackButtonProps(destination)} disabled={disabled} onClick={onClick} />;
}

/** Shared visual primitives; all values come from the existing project snapshot. */
export function PageHeading({title, description, actions}: {title:string;description?:string;actions?:ReactNode}) {
  return <div className="section-title"><div><h1>{title}</h1>{description && <p>{description}</p>}</div>{actions}</div>;
}
/** One empty state for lists and libraries: a framed mark, a clear next step. */
export function EmptyState({title, description, action, icon}: {title:string;description?:string;action?:ReactNode;icon?:ReactNode}) {
  return <div className="empty-state">
    <span className="empty-state-mark" aria-hidden="true">{icon || <Clapperboard size={22} strokeWidth={1.4} />}</span>
    <b>{title}</b>
    {description && <p>{description}</p>}
    {action && <div className="empty-state-actions">{action}</div>}
  </div>;
}
export function ProjectSummary({data}: {data:Snapshot}) {
  const scenes=data.episodes.flatMap(episode=>episode.scenes);
  const units=data.episodes.flatMap(episode=>episode.playback_units);
  const ready=units.filter(unit=>unit.video_media_id).length;
  return <dl className="project-summary" aria-label="项目制作概况">
    <div><dt>剧集</dt><dd>{data.episodes.length}<span>集</span></dd></div>
    <div><dt>场景</dt><dd>{scenes.length}<span>个场景</span></dd></div>
    <div><dt>资产</dt><dd>{data.assets.length}<span>份设定</span></dd></div>
    <div className="summary-progress"><dt>已选视频</dt><dd>{ready}<span>/ {units.length} 项</span></dd><progress aria-label="已选视频的播放项比例" max={Math.max(units.length,1)} value={ready}/></div>
  </dl>;
}
export function PageLoading() {
  return <div className="page-loading" role="status" aria-live="polite"><span>正在加载工作区…</span><div aria-hidden="true"/><div aria-hidden="true"/><div aria-hidden="true"/></div>;
}
