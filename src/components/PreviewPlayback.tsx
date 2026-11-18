import { Button } from "@arco-design/web-react";
import { Pause, Play, Volume2 } from "lucide-react";
import { StudioSlider } from "./StudioSlider";
import "./preview-playback.css";

type Props = {
  playing: boolean;
  disabled: boolean;
  currentTime: number;
  duration: number;
  volume: number;
  onToggle: () => void;
  onSeek: (time: number) => void;
  onVolumeChange: (volume: number) => void;
};

function formatTime(value: number) {
  const seconds = Number.isFinite(value) ? Math.floor(Math.max(0, value)) : 0;
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

export function PreviewPlayback({playing, disabled, currentTime, duration, volume, onToggle, onSeek, onVolumeChange}: Props) {
  const isReady = !disabled && Number.isFinite(duration) && duration > 0;
  return <div className="preview-playback" role="group" aria-label="播放控制">
    <Button size="small" aria-label={playing ? "暂停预览" : "播放预览"} disabled={!isReady}
      icon={playing ? <Pause size={16}/> : <Play size={16}/>} onClick={onToggle}/>
    <StudioSlider aria-label="预览进度" aria-valuetext={formatTime(currentTime)} max={isReady ? duration : 1}
      value={isReady ? currentTime : 0} step={0.001} disabled={!isReady} onChange={onSeek}/>
    <span>{formatTime(currentTime)} / {formatTime(duration)}</span>
    <div className="preview-playback-volume">
      <Volume2 size={15} aria-hidden="true"/>
      <StudioSlider aria-label="预览音量" aria-valuetext={`${Math.round(volume * 100)}%`} max={1} step={0.05}
        value={volume} disabled={!isReady} onChange={onVolumeChange}/>
    </div>
  </div>;
}
