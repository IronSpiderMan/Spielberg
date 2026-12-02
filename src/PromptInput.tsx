import {useId,useRef,useState} from "react";
import type {ReactNode} from "react";
import {findMentions,mentionPattern,namedMention,promptMentions,savedPromptMentions,templateMentions} from "./prompt-mentions";
import type {SavedPrompt} from "./prompt-mentions";
import type {Asset,Snapshot} from "./core";
import {assetCategoryLabel} from "./asset-categories";

export function PromptInput({value,onChange,roles,data,prompts=[],templates=[],placeholder,ariaLabel="画面描述",showLabel=false,disabled=false,onOptimize,optimizing=false,onPasteImages}:{value:string;onChange:(value:string)=>void;roles:Asset[];data?:Snapshot;prompts?:SavedPrompt[];templates?:{id:string|number;name:string;content:string}[];placeholder?:string;ariaLabel?:string;showLabel?:boolean;disabled?:boolean;onOptimize?:()=>void;optimizing?:boolean;onPasteImages?:(files:File[])=>void}) {
  const input=useRef<HTMLTextAreaElement>(null), backdrop=useRef<HTMLDivElement>(null);
  const [caret,setCaret]=useState(value.length),[focused,setFocused]=useState(false),[active,setActive]=useState(0),[dismissed,setDismissed]=useState(false);
  const listId=useId();
  const inputId=useId();
  const items=[...promptMentions(roles,data),...savedPromptMentions(prompts),...templateMentions(templates)];
  const query=value.slice(0,caret).match(/@([^@\n]*)$/);
  const options=query ? items.filter(item=>item.name.toLowerCase().includes(query[1].toLowerCase())) : [];
  const show=focused&&!dismissed&&!!query&&options.length>0&&!disabled;
  const selected=Math.min(active,options.length-1);
  const parts:ReactNode[]=[];
  const pattern=mentionPattern(items.filter(item=>item.kind!=="template"));
  let offset=0;
  for(const match of pattern?value.matchAll(pattern):[]) {
    const start=match.index!;
    parts.push(value.slice(offset,start));
    const item=namedMention(items, match[1])!;
    parts.push(<mark key={start} className={`prompt-mention ${item.kind}${data&&item.kind!=="prompt"&&!item.media?" missing":""}`}>{match[0]}</mark>);
    offset=start+match[0].length;
  }
  parts.push(value.slice(offset),"\n");
  const choose=(index:number)=>{
    if(!query||!options[index])return;
    if(options[index].kind==="template") { const content=options[index].content||""; onChange(content); setCaret(content.length); setDismissed(true); requestAnimationFrame(()=>{input.current?.focus();input.current?.setSelectionRange(content.length,content.length);}); return; }
    const start=caret-query[0].length, token=`@${options[index].name} `;
    onChange(value.slice(0,start)+token+value.slice(caret));
    setDismissed(true);
    requestAnimationFrame(()=>{input.current?.focus();input.current?.setSelectionRange(start+token.length,start+token.length);setCaret(start+token.length);});
  };
  return <div className="prompt-input">
    {(showLabel||onOptimize)&&<div className="prompt-tools">
      {showLabel&&<label htmlFor={inputId}>{ariaLabel}</label>}
      {onOptimize&&<button type="button" disabled={disabled||optimizing||!value.trim()} onClick={onOptimize}>{optimizing?"正在优化…":"优化描述"}</button>}
    </div>}
    <div className={`prompt-editor${disabled?" disabled":""}`}>
      <div ref={backdrop} className="prompt-backdrop" aria-hidden="true">{parts}</div>
      <textarea id={showLabel?inputId:undefined} ref={input} value={value} disabled={disabled} rows={4} aria-label={showLabel?undefined:ariaLabel} aria-autocomplete="list" aria-controls={show?listId:undefined} aria-activedescendant={show?`${listId}-${selected}`:undefined}
        placeholder={placeholder||(data?"描述画面，@ 引用资产或剧集.clip001.first / last / ref":"描述画面，输入 @ 引用资产")}
        onPaste={event=>{if(disabled||!onPasteImages)return;const files=Array.from(event.clipboardData.items).filter(item=>item.kind==="file"&&item.type.startsWith("image/")).map(item=>item.getAsFile()).filter((file):file is File=>file!==null);if(!files.length)return;event.preventDefault();onPasteImages(files);}}
        onFocus={()=>setFocused(true)} onBlur={()=>setFocused(false)}
        onSelect={event=>setCaret(event.currentTarget.selectionStart)}
        onKeyDown={event=>{
          if(!show||event.nativeEvent.isComposing||event.keyCode===229) return;
          switch(event.key) {
            case "ArrowDown":
            case "ArrowUp":
              if(event.shiftKey||event.altKey||event.ctrlKey||event.metaKey) return;
              event.preventDefault();
              setActive((selected+(event.key==="ArrowDown"?1:-1)+options.length)%options.length);
              break;
            case "Enter":
              if(event.shiftKey||event.altKey||event.ctrlKey||event.metaKey) return;
              event.preventDefault();
              choose(selected);
              break;
            case "Escape":
              event.preventDefault();
              event.stopPropagation();
              setDismissed(true);
              break;
          }
        }}
        onChange={event=>{onChange(event.target.value);setCaret(event.target.selectionStart);setActive(0);setDismissed(false);}}
        onScroll={event=>{if(backdrop.current){backdrop.current.scrollTop=event.currentTarget.scrollTop;backdrop.current.scrollLeft=event.currentTarget.scrollLeft;}}}
        />
    </div>
    {show&&<div className="prompt-suggestions" role="listbox" id={listId}>{options.map((item,index)=><button type="button" role="option" aria-selected={index===selected} id={`${listId}-${index}`} key={item.id} className={index===selected?"active":""} ref={node=>{if(index===selected)node?.scrollIntoView({block:"nearest"});}} onMouseDown={event=>event.preventDefault()} onClick={()=>choose(index)}><b>@{item.name}</b><small>{item.kind==="role"?assetCategoryLabel(item.category):item.description}{data&&item.kind!=="prompt"&&!item.media?" · 缺少图片":""}</small></button>)}</div>}
    {data&&findMentions(value,items).some(item=>item.kind!=="prompt"&&!item.media)&&<p className="prompt-missing">橙色引用缺少图片，请先为对应资产或片段添加图片。</p>}
  </div>;
}
