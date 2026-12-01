import { Switch, Form } from "@arco-design/web-react";
import { GENERATION_SIZES, normalizeGenerationSize } from "../../generation-sizes";
import { imageSizes, modelImageSize, modelRatio, type GenerationChoice } from "../../generation-channels";
import { GenerationParameters, MediaSizeFields } from "./GenerationFields";

export function ImageModelFields({choice,ratio,size,onChange,disabled,operation="t2i",stackedSummary}: {choice?:GenerationChoice;ratio:string;size?:string;onChange:(v:{ratio:string;size:string})=>void;disabled?:boolean;operation?:string;stackedSummary?:boolean}) {
  if (!choice || choice.capabilities.size_mode === "pixels") return <MediaSizeFields ratio={ratio} size={size} onChange={onChange} disabled={disabled} ariaPrefix="图片" stackedSummary={stackedSummary}/>;
  const actualRatio=modelRatio(choice,ratio), sizes=imageSizes(choice,actualRatio,operation);
  return <GenerationParameters ratio={actualRatio} ratios={choice?.capabilities.ratios || GENERATION_SIZES.map(g=>g.ratio)} onRatio={ratio=>onChange({ratio,size:modelImageSize(choice,ratio,undefined,operation)})}
    size={modelImageSize(choice,actualRatio,size,operation)} sizes={sizes} onSize={size=>onChange({ratio:actualRatio,size})} disabled={disabled} ariaPrefix="图片" stackedSummary={stackedSummary}/>;
}

type VideoParameterProps = {
  choice?:GenerationChoice;mode?:string;ratio:string;size?:string;onSize:(v:{ratio:string;size:string})=>void;
  resolution?:string;onResolution:(v:string)=>void;disabled?:boolean;stackedSummary?:boolean;
} & ({duration:number;onDuration:(v:number)=>void} | {duration?:never;onDuration?:never});

export function VideoGenerationParameters({choice,mode,duration,onDuration,ratio,size,onSize,resolution,onResolution,disabled,stackedSummary}: VideoParameterProps) {
  const cap=choice?.capabilities, byResolution=cap?.size_mode==="resolution", actualRatio=modelRatio(choice,ratio);
  return <GenerationParameters ratio={actualRatio} ratios={cap?.ratios || GENERATION_SIZES.map(g=>g.ratio)} onRatio={ratio=>onSize({ratio,size:byResolution?size || "1344x768":normalizeGenerationSize(ratio,size)})}
      size={byResolution?resolution || choice?.channel.resolution || "720P":normalizeGenerationSize(actualRatio,size)} sizes={byResolution?cap.resolutions || []:GENERATION_SIZES.find(g=>g.ratio===actualRatio)?.sizes || []}
      onSize={value=>byResolution?onResolution(value):onSize({ratio:actualRatio,size:value})} disabled={disabled} ariaPrefix="视频" followsFrame={byResolution && mode==="fl2v"} resolution={byResolution}
      stackedSummary={stackedSummary} duration={onDuration && {value:duration,onChange:onDuration,min:cap?.min_duration,max:cap?.max_duration,smart:cap?.smart_duration}}/>;
}

export function VideoAudioField({value=true,onChange,disabled,inline=false}: {
  value?:boolean;onChange:(value:boolean)=>void;disabled?:boolean;inline?:boolean;
}) {
  const control = <Switch aria-label="生成声音" checked={value} disabled={disabled} onChange={onChange}/>;
  if (inline) return <label className="video-audio-field video-audio-inline">
    <span>生成声音</span>
    {control}
  </label>;
  return <Form.Item label="生成声音" className="video-audio-field">
    {control}
  </Form.Item>;
}

export function VideoModelFields({audio,onAudio,...parameters}: VideoParameterProps & {audio?:boolean;onAudio?:(value:boolean)=>void}) {
  return <div className="video-model-fields">
    <VideoGenerationParameters {...parameters}/>
    {parameters.choice?.capabilities.audio && onAudio && <VideoAudioField value={audio} onChange={onAudio} disabled={parameters.disabled}/>}
  </div>;
}
