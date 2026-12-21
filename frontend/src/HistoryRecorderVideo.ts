import type { Frame } from './HistoryRecorderData';

const width = 1920,
  height = 1080,
  fps = 24;
async function decode(frame: Frame) {
  const url = URL.createObjectURL(frame.image);
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    return image;
  } finally {
    URL.revokeObjectURL(url);
  }
}

function paint(
  ctx: CanvasRenderingContext2D,
  name: string,
  frame: Frame,
  image: HTMLImageElement,
  step: number,
  total: number,
  progress: number,
) {
  ctx.fillStyle = '#101b24';
  ctx.fillRect(0, 0, width, height);
  const scale = Math.min(width / image.width, (height - 154) / image.height);
  const w = image.width * scale,
    h = image.height * scale;
  ctx.drawImage(image, (width - w) / 2, 78 + (height - 154 - h) / 2, w, h);
  ctx.fillStyle = '#63ddc5';
  ctx.fillRect(0, height - 7, Math.round(width * progress), 7);
  ctx.fillStyle = '#ffffff';
  ctx.textAlign = 'left';
  ctx.font = '600 30px system-ui';
  ctx.fillText('PCBCraft', 42, 50);
  ctx.font = '27px system-ui';
  ctx.fillStyle = '#a9c4d0';
  ctx.fillText(name, 226, 50, 1200);
  ctx.textAlign = 'right';
  ctx.fillText(frame.face, width - 42, 50, 420);
  ctx.fillText(`${step + 1} / ${total}`, width - 42, height - 30);
  ctx.textAlign = 'left';
  ctx.fillStyle = '#63ddc5';
  ctx.fillText('R' + frame.revision, 42, height - 30, 112);
  ctx.fillStyle = '#fff';
  ctx.fillText(frame.action, 180, height - 30, 1150);
}

function wait(ms: number, signal: AbortSignal) {
  return new Promise<void>((resolve, reject) => {
    if (signal.aborted) {
      reject(signal.reason);
      return;
    }
    function cancel() {
      clearTimeout(id);
      reject(signal.reason);
    }
    const id = setTimeout(() => {
      signal.removeEventListener('abort', cancel);
      resolve();
    }, ms);
    signal.addEventListener('abort', cancel, { once: true });
  });
}

// Generate a local timelapse from the selected document only. The canvas stream
// carries no microphone, screen-capture or desktop audio permissions.
export async function video(
  name: string,
  frames: Frame[],
  seconds: number,
  format: string,
  signal: AbortSignal,
  report: (step: number) => void,
) {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext('2d', { alpha: false });
  if (!ctx) throw Error('无法创建视频画布');
  let image = await decode(frames[0]);
  signal.throwIfAborted();
  paint(ctx, name, frames[0], image, 0, frames.length, 0);
  const stream = canvas.captureStream(fps);
  try {
    const recorder = new MediaRecorder(stream, { mimeType: format, videoBitsPerSecond: 5_000_000 });
    const chunks: Blob[] = [];
    let failure = '';
    let bytes = 0;
    const finished = new Promise<void>((resolve) => {
      recorder.ondataavailable = ({ data }) => {
        bytes += data.size;
        if (bytes > 96 * 1024 * 1024) failure = '视频超过 96 MiB，请缩短每帧时间';
        if (!failure && data.size) chunks.push(data);
      };
      recorder.onerror = () => {
        failure = '录制过程中发生错误';
        resolve();
      };
      recorder.onstop = () => resolve();
    });
    recorder.start(1000);
    try {
      for (let i = 0; i < frames.length; i++) {
        if (i) image = await decode(frames[i]);
        signal.throwIfAborted();
        report(i);
        const start = performance.now();
        for (;;) {
          if (failure) throw Error(failure);
          const elapsed = Math.min(1, (performance.now() - start) / (seconds * 1000));
          paint(ctx, name, frames[i], image, i, frames.length, (i + elapsed) / frames.length);
          if (elapsed >= 1) break;
          await wait(1000 / fps, signal);
        }
      }
      await wait(120, signal);
    } finally {
      if (recorder.state !== 'inactive') recorder.stop();
    }
    await finished;
    if (failure || !chunks.length) throw Error(failure || '没有生成视频数据');
    return new Blob(chunks, { type: recorder.mimeType || format });
  } finally {
    stream.getTracks().forEach((track) => track.stop());
  }
}
