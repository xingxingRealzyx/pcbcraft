import { t } from '../i18n';
import { invoke, isTauri } from '@tauri-apps/api/core';
import type { Object3D } from 'three';

export function capture(canvas: HTMLCanvasElement) {
  return new Promise<Blob>((resolve, reject) =>
    canvas.toBlob(
      (blob) => (blob ? resolve(blob) : reject(new Error(t('无法导出 PNG', 'PNG export failed')))),
      'image/png',
    ),
  );
}

export async function glb(board: Object3D) {
  // glTF uses metres and Y-up. Work on a copy, never mutate the live view.
  const { GLTFExporter } = await import('three/addons/exporters/GLTFExporter.js');
  const scene = board.clone();
  scene.scale.setScalar(0.001);
  const raw = await new GLTFExporter().parseAsync(scene, { binary: true, onlyVisible: true });
  if (!(raw instanceof ArrayBuffer)) throw Error(t('GLB 导出失败', 'GLB export failed'));
  return new Blob([raw], { type: 'model/gltf-binary' });
}

export function recordingFormat() {
  if (!HTMLCanvasElement.prototype.captureStream || !window.MediaRecorder) return;
  return ['video/mp4;codecs=avc1.42E028', 'video/mp4', 'video/webm;codecs=vp9', 'video/webm'].find(
    (format) => MediaRecorder.isTypeSupported(format),
  );
}

export async function record(
  canvas: HTMLCanvasElement,
  signal: AbortSignal,
  turn: (t: number) => void,
) {
  const mimeType = recordingFormat();
  if (!mimeType)
    throw Error(t('当前 WebView 不支持录制', 'Video recording unavailable in this WebView'));
  const stream = canvas.captureStream(30);
  try {
    const recorder = new MediaRecorder(stream, { mimeType, videoBitsPerSecond: 12_000_000 });
    const chunks: Blob[] = [];
    const done = new Promise<Blob>((resolve, reject) => {
      let frame = 0;
      let start = 0;
      function stop() {
        if (recorder.state !== 'inactive') recorder.stop();
        cancelAnimationFrame(frame);
      }
      function tick(now: number) {
        if (signal.aborted) return stop();
        start ||= now;
        const t = Math.min(1, (now - start) / 10000);
        turn(t);
        if (t === 1) stop();
        else frame = requestAnimationFrame(tick);
      }
      recorder.ondataavailable = ({ data }) => {
        if (data.size) chunks.push(data);
      };
      recorder.onerror = () => {
        stop();
        reject(Error(t('录制失败，无法编码视频', 'Recording failed during encoding')));
      };
      recorder.onstop = () => {
        cancelAnimationFrame(frame);
        signal.removeEventListener('abort', stop);
        if (signal.aborted) reject(signal.reason);
        else if (!chunks.length) reject(Error(t('没有录制到视频', 'No video recorded')));
        else resolve(new Blob(chunks, { type: mimeType }));
      };
      recorder.start();
      signal.addEventListener('abort', stop, { once: true });
      frame = requestAnimationFrame(tick);
    });
    return await done;
  } finally {
    stream.getTracks().forEach((track) => track.stop());
  }
}

export async function save(blob: Blob, docName: string, extension: string) {
  const stem =
    docName
      .replace(/\.[^.]+$/, '')
      .replace(/[^-\w]/g, '_')
      .slice(0, 90) || 'PCBCraft';
  if (isTauri()) {
    const bytes = new Uint8Array(await blob.arrayBuffer());
    const path = await invoke<string | null>('studio_save', bytes, {
      headers: { 'x-board-name': stem },
    });
    return path ? t('已保存到 ', 'Saved to') + path : t('已取消保存', 'Save canceled');
  }
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = stem + '.' + extension;
  a.click();
  window.setTimeout(() => URL.revokeObjectURL(a.href), 60_000);
  return t('已导出 ', 'Exported') + a.download;
}
