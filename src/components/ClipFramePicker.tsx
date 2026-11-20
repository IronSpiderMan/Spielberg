import { Button, Empty, Form, Message, Select, Space } from "@arco-design/web-react";
import { Film } from "lucide-react";
import { useEffect, useState } from "react";
import { imageUrl, post, type Media, type Snapshot } from "../core";
import { sceneVideos } from "../scene-generation";
import { MediaPickerModal } from "./MediaPickerDialog";

type ClipFramePickerProps = {
  data: Snapshot;
  reload: () => void | Promise<void>;
  onSelect: (media: Media) => void;
  disabled?: boolean;
  onExtracting?: (busy: boolean) => void;
} & ({ visible: boolean; onClose: () => void } | { visible?: undefined; onClose?: undefined });

export function ClipFramePicker({ data, reload, onSelect, disabled, onExtracting, visible: controlledVisible, onClose }: ClipFramePickerProps) {
  const [open, setOpen] = useState(false);
  const [clipId, setClipId] = useState<number>();
  const [videoId, setVideoId] = useState<number>();
  const [frame, setFrame] = useState("first");
  const [busy, setBusy] = useState(false);
  const visible = controlledVisible ?? open;
  useEffect(() => {
    if (visible) return;
    setClipId(undefined);
    setVideoId(undefined);
    setFrame("first");
  }, [visible]);

  const clips = data.episodes.flatMap(episode => episode.clips.filter(scene => sceneVideos(scene).length)
    .map(scene => ({ scene, label: `${episode.title} · ${scene.title}` })));
  const scene = clips.find(item => item.scene.id === clipId)?.scene;
  const videos = scene ? sceneVideos(scene) : [];
  const video = videos.find(item => item.id === videoId);
  const close = onClose ?? (() => setOpen(false));
  const select = async () => {
    if (!scene || !video || busy || disabled) return;
    setBusy(true);
    onExtracting?.(true);
    try {
      const media = await post<Media>("/media/video-frame", { project_id: data.project.id, clip_id: scene.id, media_id: video.id, frame });
      onSelect(media);
      close();
      await reload();
    } catch (error) {
      Message.error(String(error));
    } finally {
      setBusy(false);
      onExtracting?.(false);
    }
  };

  return <>
    {controlledVisible === undefined && <Button disabled={disabled} icon={<Film size={15}/>} onClick={() => setOpen(true)}>从片段选择</Button>}
    <MediaPickerModal title="从片段视频选择图片" kind="image" visible={visible} busy={busy} onClose={() => { if (!busy) close(); }} compact
      footer={<Space>
        <Button disabled={busy} onClick={close}>取消</Button>
        <Button type="primary" disabled={disabled || !video} loading={busy} onClick={() => void select()}>使用此帧</Button>
      </Space>}>
      {!clips.length ? <Empty description="暂无片段视频，请先生成视频"/> : <Form layout="vertical">
        <Form.Item label="片段">
          <Select aria-label="片段" placeholder="选择剧集中的片段" value={clipId} disabled={busy} onChange={id => {
            setClipId(id);
            setVideoId(undefined);
          }} showSearch>
            {clips.map(item => <Select.Option key={item.scene.id} value={item.scene.id}>{item.label}</Select.Option>)}
          </Select>
        </Form.Item>
        <Form.Item label="视频版本">
          <Select aria-label="视频版本" placeholder="选择视频版本" value={videoId} disabled={busy || !scene} onChange={setVideoId}>
            {videos.map((item, index) => <Select.Option key={item.id} value={item.id}>版本 {index + 1} · {item.name}</Select.Option>)}
          </Select>
        </Form.Item>
        <Form.Item label="选择画面">
          <Select aria-label="选择画面" value={frame} disabled={busy} onChange={setFrame}>
            <Select.Option value="first">首帧</Select.Option><Select.Option value="last">尾帧</Select.Option>
          </Select>
        </Form.Item>
        {video && <video key={video.id} className="frame-picker-video" src={imageUrl(video)} controls preload="metadata"/>}
        <p className="subtle">确认后提取视频的实际首帧或尾帧，并保存为项目图片。</p>
      </Form>}
    </MediaPickerModal>
  </>;
}
