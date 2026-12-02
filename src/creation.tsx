import { GenerationSelector } from "./components/generation/GenerationSelector";
import { ImageModelFields } from "./components/generation/ModelGenerationFields";
import { modelImageSize, modelRatio, selectionPayload, useGenerationSelection, validateGeneration } from "./generation-channels";
import { AssetAssignmentModal } from "./components/AssetAssignmentModal";
import { ImagePreviewModal } from "./components/ImagePreviewModal";
import { StudioMediaLibrary, useStudioMedia } from "./components/StudioMediaLibrary";
import { parseStudioImageDrag, STUDIO_IMAGE_MIME } from "./studio-media-drag";
import { GenerationModeTabs, MediaSizeFields } from "./components/generation/GenerationFields";
import { ReferenceImagePicker } from "./components/generation/ReferenceImagePicker";
import { useImageUpload } from "./hooks/useImageUpload";
import { usePromptOptimization } from "./hooks/usePromptOptimization";
import { TtsStudio } from "./TtsStudio";
import { VideoStudio } from "./VideoStudio";
import { Button,Empty,Form,Input,Message,Select,Space,Tabs,Tag } from "@arco-design/web-react";
import { CircleAlert,Image as ImageIcon,ImagePlus,LoaderCircle,Undo2 } from "lucide-react";
import React,{ lazy,startTransition,Suspense,useEffect,useRef,useState } from "react";
import { defaultGenerationSize, Media,Clip,PlaybackUnit,Snapshot,imageUrl,post } from "./core";
import { findMentions,promptMentions,resolvePromptReferences } from "./prompt-mentions";
import { PromptInput } from "./PromptInput";
import { STYLE_PRESETS } from "./prompt-presets";
import { PROMPT_TEMPLATES } from "./prompt-templates";

import { resolvePrompt, resolveReferencePrompt } from "./resolve-prompt";
import type { PoseModel } from "./PoseStudio";
const PoseStudio=lazy(()=>import("./PoseStudio"));
export function CreationDesk({data,reload,renderSequence,activeTab,onTabChange,imageSource,onImageUse,initialPrompt,initialRatio}: {data:Snapshot;reload:()=>void;renderSequence:()=>React.ReactNode;editClip:(s:Clip)=>void;activeTab:string;onTabChange:(tab:string)=>void;imageSource?:Media;onImageUse?:(media:Media)=>void;initialPrompt?:string;initialRatio?:string}) {
  const [sequenceVisited,setSequenceVisited]=useState(false);
  // Arco remembers attempted tab renders even when React suspends them. Only
  // keep the lazy panel mounted after a successful commit, so typing/polling
  // on the current tab cannot expose an unfinished panel to an urgent update.
  useEffect(()=>{if(activeTab==="sequence")setSequenceVisited(true);},[activeTab]);
  // Keep the current workbench visible until the requested lazy tab is ready.
  const changeTab=(tab:string)=>startTransition(()=>onTabChange(tab));
  const layoutClass = activeTab === "sequence" ? "sequence-active" : "images-active";
  return (
    <section className={`creation-desk ${layoutClass}`}>
      <div className="section-title page-actions">
        <div className="page-intro"><h1>工作台</h1><p>从画面构思，到镜头成片。</p></div>
      </div>
      <Tabs activeTab={activeTab} onChange={changeTab} destroyOnHide={false}>
        <Tabs.TabPane key="images" title="图片生成">
          <ImageStudio key={imageSource?.id || "default"} data={data} reload={reload} source={imageSource} onUse={onImageUse} initialPrompt={initialPrompt} initialRatio={initialRatio}/>
        </Tabs.TabPane>
        <Tabs.TabPane key="videos" title="视频生成">
          <VideoStudio key={data.project.id} data={data} reload={reload}/>
        </Tabs.TabPane>
        <Tabs.TabPane key="tts" title="语音合成">
          <TtsStudio key={data.project.id} data={data} reload={reload}/>
        </Tabs.TabPane>
        <Tabs.TabPane key="sequence" title="剧集编排">
          {(activeTab === "sequence" || sequenceVisited) && renderSequence()}
        </Tabs.TabPane>
      </Tabs>
    </section>
  );
}
function MaskPainter({source,value,onChange}:{source:Media;value?:string;onChange:(value:string|undefined)=>void}) {
  const canvas=useRef<HTMLCanvasElement>(null),maskCanvas=useRef<HTMLCanvasElement>(null),drawing=useRef(false),origin=useRef<{x:number;y:number}>({x:0,y:0}),points=useRef<{x:number;y:number}[]>([]),[loaded,setLoaded]=useState(false),[tool,setTool]=useState<"rect"|"circle"|"free">("rect");
  useEffect(()=>{let active=true;const img=new Image();img.onload=()=>{if(!active||!canvas.current||!maskCanvas.current)return;const c=canvas.current,m=maskCanvas.current;c.width=m.width=img.naturalWidth;c.height=m.height=img.naturalHeight;const ctx=c.getContext("2d")!,maskCtx=m.getContext("2d")!;ctx.clearRect(0,0,c.width,c.height);maskCtx.fillStyle="#000";maskCtx.fillRect(0,0,m.width,m.height);if(value){const overlay=new Image();overlay.onload=()=>{ctx.drawImage(overlay,0,0,c.width,c.height);maskCtx.globalCompositeOperation="destination-out";maskCtx.drawImage(overlay,0,0,m.width,m.height);maskCtx.globalCompositeOperation="source-over";};overlay.src=value;}setLoaded(true);};img.src=imageUrl(source);return()=>{active=false;};},[source.id]);
  const pos=(e:React.PointerEvent<HTMLCanvasElement>)=>{const c=canvas.current!,r=c.getBoundingClientRect();return{x:(e.clientX-r.left)*c.width/r.width,y:(e.clientY-r.top)*c.height/r.height};};
  const drawShape=(p:{x:number;y:number},commit=false)=>{const c=canvas.current!,ctx=c.getContext("2d")!,m=maskCanvas.current!,mc=m.getContext("2d")!,o=origin.current;ctx.clearRect(0,0,c.width,c.height);ctx.fillStyle="rgba(255,55,40,.38)";ctx.beginPath();if(tool==="rect")ctx.rect(o.x,o.y,p.x-o.x,p.y-o.y);else if(tool==="circle"){const radius=Math.min(Math.abs(p.x-o.x),Math.abs(p.y-o.y)),x=o.x+(p.x<o.x?-radius:radius),y=o.y+(p.y<o.y?-radius:radius);ctx.ellipse(x,y,radius,radius,0,0,Math.PI*2);}else{points.current.forEach((point,i)=>i?ctx.lineTo(point.x,point.y):ctx.moveTo(point.x,point.y));ctx.closePath();}ctx.fill();if(commit){mc.globalCompositeOperation="destination-out";mc.beginPath();if(tool==="rect")mc.rect(o.x,o.y,p.x-o.x,p.y-o.y);else if(tool==="circle"){const radius=Math.min(Math.abs(p.x-o.x),Math.abs(p.y-o.y)),x=o.x+(p.x<o.x?-radius:radius),y=o.y+(p.y<o.y?-radius:radius);mc.ellipse(x,y,radius,radius,0,0,Math.PI*2);}else{points.current.forEach((point,i)=>i?mc.lineTo(point.x,point.y):mc.moveTo(point.x,point.y));mc.closePath();}mc.fill();mc.globalCompositeOperation="source-over";}};
  const stroke=(e:React.PointerEvent<HTMLCanvasElement>,begin:boolean)=>{const c=canvas.current!,p=pos(e);if(begin){c.setPointerCapture(e.pointerId);drawing.current=true;origin.current=p;points.current=[p];return;}if(tool==="free")points.current.push(p);drawShape(p);};
  const finish=(e:React.PointerEvent<HTMLCanvasElement>)=>{if(!drawing.current)return;drawing.current=false;const p=pos(e),m=maskCanvas.current;if(m){if(tool==="free")points.current.push(p);drawShape(p,true);onChange(m.toDataURL("image/png"));}};
  const start=(e:React.PointerEvent<HTMLCanvasElement>)=>{if(loaded)stroke(e,true);};
  const move=(e:React.PointerEvent<HTMLCanvasElement>)=>{if(drawing.current)stroke(e,false);};
  return <div className="mask-painter"><div className="mask-painter-head"><span>框选要修改的区域</span><Space size={6}><Button size="mini" type={tool==="rect"?"primary":"secondary"} onClick={()=>setTool("rect")}>矩形框</Button><Button size="mini" type={tool==="circle"?"primary":"secondary"} onClick={()=>setTool("circle")}>圆框</Button><Button size="mini" type={tool==="free"?"primary":"secondary"} onClick={()=>setTool("free")}>任意形状</Button><Button size="mini" icon={<Undo2 size={14}/>} disabled={!value} onClick={()=>{const c=canvas.current,m=maskCanvas.current;if(c&&m){c.getContext("2d")!.clearRect(0,0,c.width,c.height);const mc=m.getContext("2d")!;mc.globalCompositeOperation="source-over";mc.fillStyle="#000";mc.fillRect(0,0,m.width,m.height);onChange(undefined);}}}>清除</Button></Space></div><div className="mask-painter-canvas"><img src={imageUrl(source)} alt="图生图原图"/><canvas ref={canvas} onPointerDown={start} onPointerMove={move} onPointerUp={finish} onPointerCancel={finish}/><canvas ref={maskCanvas} hidden/></div><p className="helper">拖动绘制选区。红色区域会以透明蒙版提交，支持蒙版的模型可按选区重绘。</p></div>;
}
function ImagePreviewEmpty({busy,failed,compact}:{busy:boolean;failed:boolean;compact:boolean}) {
  const title=busy?"画面正在生成":failed?"本次未生成图片":"图片预览";
  const description=busy?"完成的图片将依次展示":failed?"调整描述或参数后再试一次":null;
  if(compact) return <Empty icon={busy?<LoaderCircle size={22}/>:failed?<CircleAlert size={22}/>:<ImageIcon size={22}/>} description={<><b>{busy||failed?title:"生成的图片将显示在这里"}</b>{description&&<p>{description}</p>}</>}/>;
  return <div className={`image-preview-empty${busy?" is-busy":failed?" is-error":""}`}>
    <div className="image-preview-empty-content">
      <div className="image-preview-empty-art" aria-hidden="true">
        <span className="image-preview-empty-sheet"/>
        <span className="image-preview-empty-sheet"/>
        <span className="image-preview-empty-sheet image-preview-empty-front">
          {busy?<LoaderCircle size={30} strokeWidth={1.4}/>:failed?<CircleAlert size={30} strokeWidth={1.4}/>:<ImageIcon size={32} strokeWidth={1.3}/>}
        </span>
      </div>
      <div className="image-preview-empty-caption"><span>{title}</span>{description&&<p>{description}</p>}</div>
    </div>
  </div>;
}
export function ImageStudio({data,reload,source,initialPrompt="",initialRatio="16:9",onUse,onBusyChange,compact=false,dialogLayout=compact}: {
  data:Snapshot;
  reload:()=>void;
  source?:Media;
  initialPrompt?:string;
  initialRatio?:string;
  onUse?:(media:Media)=>void;
  onBusyChange?:(busy:boolean)=>void;
  compact?:boolean;
  dialogLayout?:boolean;
}) {
  const generation=useGenerationSelection(data.settings,"image");
  const [mode,setMode]=useState(source?"i2i":"t2i"),[prompt,setPrompt]=useState(initialPrompt),[ratio,setRatio]=useState(initialRatio),[size,setSize]=useState(defaultGenerationSize(initialRatio)),[refs,setRefs]=useState<number[]>(source?[source.id]:[]),[busy,setBusy]=useState(false),[results,setResults]=useState<(Media|null)[]>([]);
  const [count,setCount]=useState(1),[completed,setCompleted]=useState(0),[failures,setFailures]=useState<string[]>([]),[mask,setMask]=useState<string>();
  const [poseDraft,setPoseDraft]=useState<PoseModel[]>();
  const imageLibrary=useStudioMedia(data.media,"image");
  const [assignResult,setAssignResult]=useState<Media|null>(null);
  const [poseOpen,setPoseOpen]=useState(false),[poseMedia,setPoseMedia]=useState<Media[]>([]);
  const { uploading, inProgress: uploadInProgress, uploadImages } = useImageUpload({projectId:data.project.id,reload,refreshError:"图片已保存，但刷新素材失败"});
  const { optimizing, optimize: optimizePrompt } = usePromptOptimization();
  const [assetPreview,setAssetPreview]=useState<Media|null>(null);
  const [referenceDragOver,setReferenceDragOver]=useState(false);
  const referenceDragDepth=useRef(0);
  const availableMedia=[...new Map([...imageLibrary.items,...poseMedia,...data.media].map(item=>[item.id,item])).values()];
  const pasteImages=async(files:File[])=>{
    if(uploadInProgress.current||generating.current)return;
    await uploadImages(files, {pasted:true,onUploaded:media=>{
      setPoseMedia(items=>[...items,media]);
      setRefs(ids=>[...new Set([...ids,media.id])]);setMode("i2i");
    },onComplete:count=>Message.success(`${count} 张图片已入库，并选为参考图`)});
  };
  const generating=useRef(false);
  const referenceDragDisabled=busy||uploading||optimizing;
  const clearReferenceDrag=()=>{
    referenceDragDepth.current=0;
    setReferenceDragOver(false);
  };
  useEffect(()=>{
    // A drag can finish outside this panel or be cancelled with Escape.
    window.addEventListener("dragend",clearReferenceDrag,true);
    window.addEventListener("drop",clearReferenceDrag,true);
    return()=>{
      window.removeEventListener("dragend",clearReferenceDrag,true);
      window.removeEventListener("drop",clearReferenceDrag,true);
    };
  },[]);
  useEffect(()=>{if(referenceDragDisabled)clearReferenceDrag();},[referenceDragDisabled]);
  const isStudioImageDrag=(event:React.DragEvent<HTMLDivElement>)=>event.dataTransfer.types.includes(STUDIO_IMAGE_MIME);
  const enterReferenceDrag=(event:React.DragEvent<HTMLDivElement>)=>{
    if(!isStudioImageDrag(event))return;
    event.preventDefault();
    referenceDragDepth.current++;
    if(!referenceDragDisabled)setReferenceDragOver(true);
  };
  const overReferenceDrag=(event:React.DragEvent<HTMLDivElement>)=>{
    if(!isStudioImageDrag(event))return;
    event.preventDefault();
    event.stopPropagation();
    event.dataTransfer.dropEffect=referenceDragDisabled?"none":"copy";
  };
  const leaveReferenceDrag=(event:React.DragEvent<HTMLDivElement>)=>{
    if(!isStudioImageDrag(event))return;
    referenceDragDepth.current=Math.max(0,referenceDragDepth.current-1);
    if(!referenceDragDepth.current)setReferenceDragOver(false);
  };
  const dropReferenceImage=(event:React.DragEvent<HTMLDivElement>)=>{
    if(!isStudioImageDrag(event))return;
    // Capture the drop before a textarea can insert any drag payload.
    event.preventDefault();
    event.stopPropagation();
    clearReferenceDrag();
    if(referenceDragDisabled||generating.current||uploadInProgress.current)return;
    const payload=parseStudioImageDrag(event.dataTransfer.getData(STUDIO_IMAGE_MIME));
    if(!payload||payload.projectId!==data.project.id)return;
    const media=availableMedia.find(item=>item.id===payload.mediaId&&item.kind==="image");
    if(!media)return;
    setRefs(ids=>[...new Set([...ids,media.id])]);
    setMode("i2i");
    if(!refs.includes(media.id))Message.success("已添加为图生图参考图");
  };
  const prompts=[...data.prompts,...STYLE_PRESETS];
  const templates=[...PROMPT_TEMPLATES,...data.prompts];
  const succeeded = results.filter(Boolean).length;
  const generationState = busy ? "生成中" : failures.length ? (succeeded ? "部分完成" : "生成失败") : succeeded ? "已完成" : "等待创作";
  const paintSource=source||availableMedia.find(m=>m.id===refs[0]);
  useEffect(()=>setMask(undefined),[paintSource?.id]);
  const expandedPrompt=resolvePromptReferences(prompt,prompts);
  const optimize=()=>optimizePrompt({projectId:data.project.id,prompt,kind:"image",imageIds:mode==="i2i"?[...refs,...imageRefs.flatMap(r=>r.media?[r.media.id]:[])]:[],onOptimized:setPrompt});
  const imageRefs=findMentions(expandedPrompt,promptMentions(data.assets,mode==="i2i"?data:undefined));
  const generate=async()=>{
    if(generating.current||uploadInProgress.current||optimizing) return;
    if(!expandedPrompt.trim()) return Message.warning("请填写画面描述");
    const ids=[...new Set([...refs,...imageRefs.flatMap(r=>r.media?[r.media.id]:[])])];
    if(mode==="i2i" && imageRefs.some(r=>!r.media)) return Message.warning("引用的资产或片段尚无图片，请先添加对应图片");
    if(mode==="i2i" && !ids.length) return Message.warning("请选择参考图，或 @ 有图片的资产或片段");
    try {validateGeneration(generation.choice,mode,{images:mode==="i2i"?ids.length:0});}
    catch(error){return Message.warning(String(error));}
    generating.current=true;
    setBusy(true);
    setResults(Array.from({length:count},()=>null));
    setCompleted(0);
    setFailures([]);
    onBusyChange?.(true);
    const payload={project_id:data.project.id,operation:mode,prompt:mode==="i2i" ? resolveReferencePrompt(expandedPrompt,data) : resolvePrompt(expandedPrompt,data.assets),aspect_ratio:modelRatio(generation.choice,ratio),size:modelImageSize(generation.choice,ratio,size,mode),...selectionPayload(generation.choice),image_media_ids:mode==="i2i"?ids:[],mask_data_url:mode==="i2i"&&generation.choice?.capabilities.mask?mask:undefined};
    try {
      const outcomes=await Promise.allSettled(Array.from({length:count},async(_,index)=>{
        try {
          const media=await post<Media>("/generations/image",payload);
          setResults(current=>current.map((item,i)=>i===index?media:item));
          imageLibrary.remember(media);
          return media;
        } catch(e) {
          setFailures(current=>[...current,`第 ${index+1} 张：${String(e)}`]);
          throw e;
        } finally {
          setCompleted(current=>current+1);
        }
      }));
      const succeeded=outcomes.filter(item=>item.status==="fulfilled").length;
      if(succeeded===count) Message.success(`${succeeded} 张图片已保存到素材库`);
      else if(succeeded) Message.warning(`已生成 ${succeeded} 张，${count-succeeded} 张失败`);
      else Message.error("图片生成失败，请查看错误信息");
      if(succeeded) {
        try {await reload();} catch(e) {Message.error(`图片已入库，但刷新素材失败：${String(e)}`);}
      }
    } finally {
      generating.current=false;
      setBusy(false);
      onBusyChange?.(false);
    }
  };
  const generationOptions =
    <Form layout="vertical" className="studio-generation-options" aria-label="图片生成设置">
      <GenerationSelector settings={data.settings} kind="image" value={generation.value} onChange={generation.setValue} disabled={busy||uploading}/>
      <ImageModelFields stackedSummary disabled={busy||uploading} choice={generation.choice} operation={mode} ratio={ratio} size={size} onChange={value=>{setRatio(value.ratio);setSize(value.size);}}/>
    </Form>;
  const submitRow = <div className="generation-submit-row">
    <Select className="generation-count" aria-label="生成数量" value={count} onChange={setCount}
      disabled={busy||uploading} options={[1,2,3,4].map(value=>({label:`${value} 张`,value}))}/>
    <Button className="generation-submit" type="primary" long loading={busy}
      disabled={busy||uploading||optimizing||!generation.choice||!prompt.trim()||(mode==="i2i"&&!refs.length&&!imageRefs.some(ref=>ref.media))}
      onClick={generate} icon={<ImagePlus size={16}/>}>
      {busy?`生成中 ${completed} / ${count}`:`生成 ${count} 张图片`}
    </Button>
  </div>;
  const promptPlaceholder = dialogLayout
    ? "描述你想生成的场景、人物和画面风格。"
    : mode==="i2i"
      ? "描述画面，输入 @ 引用资产、@prompt 常用提示词、@template 选择模板；也可用 @资产.图片名 或 @剧集名.clip001.first / last / ref 自动添加参考图"
      : "描述画面，输入 @ 引用资产、@prompt 常用提示词，或 @template 选择模板";
  const pasteHint = dialogLayout
    ? `输入 @ 引用资产${mode==="i2i"?"、片段画面":""}、提示词或模板。粘贴图片可添加参考图。`
    : "可直接粘贴图片，自动存入素材库并选为图生图参考图";
  return <><Suspense fallback={<p role="status">正在加载 3D 姿势编辑器…</p>}>{poseOpen&&<PoseStudio initialModels={poseDraft} onModelsChange={setPoseDraft} projectId={data.project.id} size={size} onClose={()=>setPoseOpen(false)} onUse={media=>{setPoseMedia(items=>[...items,media]);setRefs(ids=>[...ids,media.id]);setPoseOpen(false);Promise.resolve().then(reload).catch(e=>Message.error(`截图已保存，但刷新失败：${String(e)}`));}}/>}</Suspense><div className="creation-split image-creation-split"><div className={`creation-panel image-reference-drop-target${referenceDragOver?" is-drag-over":""}`}
    onDragEnterCapture={enterReferenceDrag} onDragOverCapture={overReferenceDrag}
    onDragLeaveCapture={leaveReferenceDrag} onDropCapture={dropReferenceImage}>
    {referenceDragOver&&<div className="image-reference-drop-feedback" role="status"><ImagePlus size={24}/><span>松开添加为图生图参考图</span></div>}{!dialogLayout&&<div className="generation-panel-heading"><h2>图片生成</h2></div>}
    {!dialogLayout&&generationOptions}
    <GenerationModeTabs value={mode} onChange={setMode} disabled={busy}
      modes={[{value:"t2i",label:"文生图",disabled:!!source},{value:"i2i",label:"图生图"}]}/>
    <Form layout="vertical" disabled={busy} className="generation-prompt-form">
      <div className="generation-prompt-field">
        <PromptInput value={prompt} onChange={setPrompt} roles={data.assets} data={mode==="i2i"?data:undefined}
          prompts={prompts} templates={templates} placeholder={promptPlaceholder} showLabel={dialogLayout}
          disabled={busy||optimizing||uploading} onPasteImages={files=>void pasteImages(files)}
          onOptimize={optimize} optimizing={optimizing}/>
        <p className="helper" role="status">{uploading?"正在上传粘贴的图片…":pasteHint}</p>
      </div>
      {mode==="i2i"&&<Form.Item label="参考图片">
        <Button className="pose-entry" onClick={()=>setPoseOpen(true)}>3D 参考 · 人物与基础体积</Button>
        <ReferenceImagePicker media={availableMedia} value={refs} onChange={setRefs} disabled={busy||uploading} onPreview={setAssetPreview}/>
        {paintSource&&generation.choice?.capabilities.mask&&<MaskPainter key={paintSource.id} source={paintSource} value={mask} onChange={setMask}/>}
        <div className="reference-strip">{imageRefs.map(r=>r.media&&!refs.includes(r.media.id)
          ? <button type="button" className="reference-preview-button" key={r.id} title={`放大查看 @${r.name}`}
              aria-label={`放大查看 @${r.name}`} onClick={()=>setAssetPreview(r.media!)}><img src={imageUrl(r.media)} alt={r.name}/></button>
          : !r.media?<Tag color="red" key={r.id}>{r.name} 缺少图片</Tag>:null)}</div>
        {generation.choice&&<p className="helper">当前模型最多支持 {generation.choice.capabilities.max_images || 0} 张参考图{generation.choice.capabilities.mask?"，可绘制蒙版":""}。</p>}
      </Form.Item>}
    </Form>
    {dialogLayout?<div className="image-generator-actions">{generationOptions}{submitRow}</div>:submitRow}
    </div>
    <div className="creation-panel image-result" aria-busy={busy}>
      <div className="generation-preview-heading">
        <h2>生成预览</h2>
        {(!compact||busy||failures.length>0||succeeded>0)&&<span role="status"
          className={`generation-state${busy?" is-busy":failures.length?" is-error":succeeded?" is-ready":""}`}>{generationState}</span>}
      </div>
      <div className="generation-preview-body">
        {results.some(Boolean)?<div className={`image-results-grid${results.length===1?" single":""}`}>
          {results.map((result,index)=>result&&<article className="image-result-card" key={`${index}-${result.id}`}>
            <button type="button" className="image-result-preview" aria-label={`预览 ${result.name}`} onClick={()=>setAssetPreview(result)}>
              <img src={imageUrl(result)} alt={result.name}/>
            </button>
            <p>第 {index+1} 张 · {result.name} · 已入库</p>
            <div className="image-result-actions">
              <Button size="small" disabled={busy} onClick={()=>setAssignResult(result)}>设置用途</Button>
              {onUse&&<Button type="primary" disabled={busy} onClick={()=>onUse(result)}>使用第 {index+1} 张图片</Button>}
            </div>
          </article>)}
        </div>:<ImagePreviewEmpty busy={busy} failed={failures.length>0} compact={compact}/>}
        <div role="status" aria-live="polite">{busy&&<div className="generation-progress">
          <progress aria-label="图片生成进度" max={count} value={completed}/>
          <p className="helper">已处理 {completed} / {count} 张 · 成功 {succeeded} 张{failures.length>0?` · 失败 ${failures.length} 张`:""}</p>
        </div>}</div>
        {failures.length>0&&<div className="image-generation-errors" role="alert">{failures.map(error=><p key={error}>{error}</p>)}</div>}
        {source&&<>
          <p className="helper">原图 · {source.name}</p>
          <button type="button" className="image-result-preview" onClick={()=>setAssetPreview(source)} aria-label="预览原图">
            <img src={imageUrl(source)} alt={`原图：${source.name}`} style={{maxHeight:180}}/>
          </button>
          <p className="helper">满意后点击「替换原图」，再保存片段。原图仍保留在素材库。</p>
        </>}
      </div>
      {!compact&&<StudioMediaLibrary kind="image" items={imageLibrary.items} projectId={data.project.id} imageDragDisabled={referenceDragDisabled}/>}
    </div>
  </div>
  {assignResult&&<AssetAssignmentModal key={assignResult.id} media={assignResult} data={data} reload={reload}
    onClose={()=>setAssignResult(null)} title="设置生成图片用途" usageLabel="设置为" successMessage="图片用途已更新"/>}
  <ImagePreviewModal media={assetPreview} onClose={()=>setAssetPreview(null)}
    footer={<Button onClick={()=>{setAssignResult(assetPreview);setAssetPreview(null);}}>设置用途</Button>}/>
  </>;
}
export function SequencePreview({ units, skippedCount }: { units: PlaybackUnit[]; skippedCount: number }) {
  const [index, setIndex] = useState(0);
  const [autoPlay, setAutoPlay] = useState(false);
  const player = useRef<HTMLVideoElement>(null);
  const unit = units[index];
  if (!unit) return <Empty description={skippedCount ? "请在编排列表中选择视频后预览" : "添加场景后开始编排"} />;

  const restart = () => {
    if (index > 0) {
      setAutoPlay(true);
      setIndex(0);
    } else if (player.current) {
      player.current.currentTime = 0;
      void player.current.play().catch(() => Message.warning("请点击播放器开始播放"));
    }
  };

  return <div className="sequence-player">
    <video
      ref={player}
      key={index}
      src={imageUrl(unit.video_media)}
      controls
      autoPlay={autoPlay}
      onEnded={() => {
        if (index < units.length - 1) {
          setAutoPlay(true);
          setIndex(index + 1);
        }
      }}
      onError={() => Message.error("视频无法播放，请检查文件或更换版本")}
    />
    <div>
      <span>即时串播 · {index + 1} / {units.length} · {unit.title}{skippedCount > 0 && ` · 跳过 ${skippedCount} 项未选视频`}</span>
      <Button size="mini" onClick={restart}>从头播放</Button>
    </div>
  </div>;
}
