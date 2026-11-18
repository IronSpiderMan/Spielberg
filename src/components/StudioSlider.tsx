import type { CSSProperties, InputHTMLAttributes } from "react";
import "./studio-slider.css";

export function StudioSlider({min=0, max, value, onChange, ...props}: Omit<InputHTMLAttributes<HTMLInputElement>,
  "type" | "className" | "style" | "min" | "max" | "value" | "onChange"> & {
    min?: number; max: number; value: number; onChange: (value: number) => void;
  }) {
  const progress = Math.max(0, Math.min(100, (value - min) / (max - min) * 100));
  return <input {...props} type="range" className="studio-slider" min={min} max={max} value={value}
    style={{"--studio-slider-progress": `${progress}%`} as CSSProperties}
    onChange={event => onChange(event.currentTarget.valueAsNumber)}/>;
}
