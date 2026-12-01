import { memo, useMemo, useRef } from "react";
import { Button } from "@arco-design/web-react";
import { FileText } from "lucide-react";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ScreenplayInput } from "./ScreenplayInput";
import type { PromptMention } from "../prompt-mentions";
import "../screenplays.css";

const Preview = memo(function Preview({ content }: { content: string }) {
  return <Markdown remarkPlugins={[remarkGfm]} skipHtml
    components={{ a: ({ children, href }) => <a href={href} target="_blank" rel="noopener noreferrer">{children}</a> }}>{content}</Markdown>;
});
const noMentions: PromptMention[] = [];
type Props = {
  value: string; onChange: (value: string) => void; disabled?: boolean;
  mentions?: PromptMention[]; template?: string;
  label?: string; previewLabel?: string; placeholder?: string;
};

/** Shared Markdown writing surface for episode scripts and project documents. */
export function MarkdownEditor({ value, onChange, disabled = false, mentions = noMentions,
  template, label = "Markdown 文档内容", previewLabel = "文档实时预览", placeholder = "在这里编写 Markdown 文档…" }: Props) {
  const editor = useRef<HTMLTextAreaElement>(null);
  const stats = useMemo(() => ({ characters: value.replace(/\s/g, "").length, lines: value.split("\n").length }), [value]);
  return <>
    <div className="screenplay-panels"><div className="screenplay-source"><div className="screenplay-panel-label">编辑</div>
      <ScreenplayInput inputRef={editor} value={value} disabled={disabled} mentions={mentions} onChange={onChange} label={label} placeholder={placeholder} />
    </div><div className="screenplay-preview"><div className="screenplay-panel-label">预览</div><article className="screenplay-markdown" aria-label={previewLabel}>
      {value ? <Preview content={value} /> : <div className="screenplay-preview-empty">
        <FileText size={32} /><p>在左侧开始编写，预览会实时更新</p>
        {template && <Button size="small" disabled={disabled} onClick={() => onChange(template)}>使用剧本模板</Button>}
      </div>}
    </article></div></div>
    <footer className="screenplay-footer"><span>{stats.characters} 字符 · {stats.lines} 行</span></footer>
  </>;
}
