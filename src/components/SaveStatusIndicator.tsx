import { CircleAlert, CircleCheck } from "lucide-react";

export function SaveStatusIndicator({ dirty }: { dirty: boolean }) {
  const label = dirty ? "未保存" : "已保存";
  const Icon = dirty ? CircleAlert : CircleCheck;

  return <span className="save-status-indicator" data-dirty={dirty} role="status" title={label}>
    <Icon size={16} aria-hidden="true" />
    <span className="save-status-label">{label}</span>
  </span>;
}
