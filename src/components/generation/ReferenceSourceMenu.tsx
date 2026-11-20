import { Button, Dropdown } from "@arco-design/web-react";
import { ChevronDown, Plus } from "lucide-react";
import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import "./reference-source-menu.css";

type ReferenceSourceItem = {
  label: string;
  icon: ReactNode;
  onClick: () => void;
  disabled?: boolean;
};

export function ReferenceSourceMenu({ label, disabled, loading, items, triggerText = "添加" }: {
  label: string;
  disabled?: boolean;
  loading?: boolean;
  items: ReferenceSourceItem[];
  triggerText?: string;
}) {
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const menuId = useId();
  const locked = disabled || loading;

  useEffect(() => {
    if (locked) setOpen(false);
    if (!open || locked) return;
    const frame = requestAnimationFrame(() => menu.current?.querySelector<HTMLElement>("button:not(:disabled)")?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [open, locked]);

  const close = () => {
    setOpen(false);
    trigger.current?.focus({ preventScroll: true });
  };
  const onEscape = (event: KeyboardEvent<HTMLElement>) => {
    if (!open || event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    close();
  };

  return <Dropdown trigger="click" position="br" popupVisible={open && !locked} onVisibleChange={setOpen} disabled={locked}
    droplist={<div ref={menu} id={menuId} className="reference-source-menu" onKeyDown={onEscape}>
      {items.map(item => <Button key={item.label} type="text" icon={item.icon} disabled={item.disabled} onClick={() => {
        close();
        item.onClick();
      }}>{item.label}</Button>)}
    </div>}>
    <Button ref={trigger} size="mini" disabled={locked} loading={loading} aria-label={label} aria-expanded={open && !locked}
      aria-controls={open && !locked ? menuId : undefined} onKeyDown={onEscape}
      onMouseDown={event => {
        // Closing prompt suggestions on blur can move the trigger before the click lands.
        if (event.button === 0) event.preventDefault();
      }} onClick={() => trigger.current?.focus({ preventScroll: true })}
      icon={triggerText === "添加" ? <Plus size={13}/> : undefined}>
      {triggerText}<ChevronDown size={12}/>
    </Button>
  </Dropdown>;
}
