import { t as uiText } from './i18n';
import { useEffect, useRef, useState } from 'react';
import type { Doc } from './model';
import {
  archive,
  MAX_FRAMES,
  openArchive,
  Records,
  supported,
  type Frame,
} from './HistoryRecorderData';
import { video } from './HistoryRecorderVideo';
import './HistoryRecorder.css';

export { markHistoryEdit } from './HistoryRecorderData';

type Props = { doc?: Doc | null; open: boolean; recovery?: () => void; onClose: () => void };
const sleep = (s: number) => Math.round(1000 * s);
const secondsLabel = (s: number) =>
  document.documentElement.lang === 'en'
    ? +s.toFixed(1) + ' s'
    : s < 60
      ? `${+s.toFixed(1)} 秒`
      : `${Math.floor(s / 60)} 分 ${Math.ceil(s % 60)} 秒`;
function Paint({ frame }: { frame: Frame }) {
  const [link, setLink] = useState('');
  useEffect(() => {
    const url = URL.createObjectURL(frame.image);
    setLink(url);
    return () => URL.revokeObjectURL(url);
  }, [frame]);
  return link ? <img src={link} alt={'设计画面 · 修订 ' + frame.revision} /> : null;
}

function Viewer({
  doc,
  onClose,
  records,
  recovery,
  notify,
}: Omit<Props, 'open'> & {
  records: Records;
  notify: () => void;
}) {
  const modal = useRef<HTMLDialogElement>(null);
  const abort = useRef<AbortController | null>(null);
  const file = useRef<HTMLInputElement>(null);
  const [loaded, setLoaded] = useState<{ name: string; frames: Frame[] }>();
  const [step, setStep] = useState<number | null>(null);
  const [seconds, setSeconds] = useState(0.8);
  const [playing, setPlaying] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const [busy, setBusy] = useState<'video' | 'json' | 'read' | null>(null);
  const [status, setStatus] = useState('');
  const [format, setFormat] = useState<string>();
  const tab = doc && supported(doc) ? records.get(doc.id) : null;
  const name = (loaded?.name ?? doc?.name ?? '').split(/[\\/]/).pop() || 'PCBCraft';
  const frames = loaded?.frames ?? tab?.frames.filter((f) => f.image.size > 0) ?? [];
  const last = frames.length - 1;
  const at = Math.min(step ?? last, last);
  const current = frames[at];
  const exporting = !!busy;
  useEffect(() => {
    const el = modal.current!;
    let active = true;
    el.showModal();
    void import('./studio/media')
      .then((m) => {
        if (active) setFormat(m.recordingFormat());
      })
      .catch((e) => {
        if (active) setStatus('无法加载视频模块 · ' + String(e));
      });
    return () => {
      active = false;
      abort.current?.abort();
      el.close();
    };
  }, []);
  useEffect(() => {
    if (!playing || last < 0) return;
    if (at >= last) {
      setPlaying(false);
      return;
    }
    const timer = setTimeout(() => setStep(at + 1), sleep(seconds));
    return () => clearTimeout(timer);
  }, [playing, at, last, seconds]);
  useEffect(() => {
    modal.current
      ?.querySelector('.history-list [aria-current=step]')
      ?.scrollIntoView({ block: 'nearest' });
  }, [at]);
  function seek(n: number) {
    setStep(n);
    setPlaying(false);
    setConfirmClear(false);
  }
  async function exportFile(kind: 'video' | 'json') {
    if (!current || exporting) return;
    const stop = new AbortController();
    abort.current = stop;
    setStatus('');
    setBusy(kind);
    setPlaying(false);
    setConfirmClear(false);
    try {
      const { save } = await import('./studio/media');
      const out =
        kind === 'json'
          ? await archive(name, doc!.kind, frames)
          : await video(name, frames, seconds, format!, stop.signal, (n) => {
              setStep(n);
              setStatus(`正在录制 · ${n + 1} / ${frames.length}`);
            });
      stop.signal.throwIfAborted();
      const ext = kind === 'json' ? 'json' : out.type.startsWith('video/mp4') ? 'mp4' : 'webm';
      setStatus(await save(out, name.replace(/\.[^.]+$/, '') + '-history.' + ext, ext));
    } catch (e) {
      setStatus(stop.signal.aborted ? uiText('已取消导出') : '导出失败 · ' + String(e));
    } finally {
      setBusy(null);
      abort.current = null;
    }
  }
  async function load(source: File) {
    setBusy('read');
    setPlaying(false);
    setStatus('');
    setConfirmClear(false);
    try {
      setLoaded(await openArchive(source));
      setStep(0);
    } catch (e) {
      setStatus('无法读取 · ' + String(e));
    } finally {
      setBusy(null);
    }
  }
  return (
    <dialog
      ref={modal}
      className="history-dialog"
      aria-label={uiText('设计过程回放')}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      <header>
        <strong>{uiText('设计过程回放')}</strong>
        <span title={name}>{name}</span>
        {loaded ? (
          <b>{uiText('记录文件')}</b>
        ) : (
          tab && (
            <b className={tab.paused ? 'paused' : ''}>
              {tab.paused ? uiText('已暂停') : uiText('记录中')}
            </b>
          )
        )}
        {recovery && (
          <button disabled={exporting} onClick={recovery}>
            {uiText('恢复中心')}
          </button>
        )}
        <button onClick={onClose}>
          {uiText('关闭')} <kbd>Esc</kbd>
        </button>
      </header>
      <section>
        <div className="history-stage">
          {current ? (
            <>
              <Paint frame={current} />
              <div className="history-meta">
                <b>R{current.revision}</b>
                <span>
                  {uiText(current.action)}　·　{uiText(current.face)}
                </span>
                <span>
                  {current.count} {uiText('图元')}
                </span>
              </div>
            </>
          ) : (
            <span>
              {tab ? uiText('暂时没有可回放的画面') : uiText('打开原理图、PCB 或设计记录文件')}
            </span>
          )}
        </div>
        <div className="history-list" aria-label={uiText('修订时间轴')}>
          {frames.map((f, i) => (
            <button
              key={i}
              onClick={() => seek(i)}
              disabled={exporting}
              aria-current={i === at ? 'step' : undefined}
            >
              <span>R{f.revision}</span>
              <strong>{uiText(f.action)}</strong>
              <time>{new Date(f.time).toLocaleTimeString('zh-CN', { hour12: false })}</time>
            </button>
          ))}
        </div>
      </section>
      <div className="history-player">
        <button
          disabled={last < 1 || exporting}
          onClick={() => {
            if (!playing && at >= last) setStep(0);
            setPlaying(!playing);
          }}
        >
          {playing ? uiText('暂停回放') : uiText('播放')}
        </button>
        <input
          type="range"
          aria-label={uiText('回放进度')}
          min={0}
          max={Math.max(last, 0)}
          disabled={last < 1 || exporting}
          value={Math.max(0, at)}
          onChange={(e) => seek(+e.target.value)}
        />
        <span>
          {at + 1} / {last + 1}
        </span>
        <select
          aria-label={uiText('每帧时长')}
          value={seconds}
          disabled={exporting}
          onChange={(e) => setSeconds(+e.target.value)}
        >
          {[0.25, 0.5, 0.8, 1, 2].map((n) => (
            <option value={n} key={n}>
              {n} {uiText('秒 / 帧')}
            </option>
          ))}
        </select>
        <span>
          {uiText('约')} {secondsLabel(seconds * frames.length)}
        </span>
      </div>
      <div className="history-status" role="status">
        {status ||
          (loaded
            ? uiText('离线查看已导出的记录，当前文档保持原样。')
            : uiText(
                `仅在本机内存中保留设计画面，每份文档最多 ${MAX_FRAMES} 帧，所有文档合计 24 MiB。`,
                'Recording locally in memory. Up to ' +
                  MAX_FRAMES +
                  ' frames per document and 24 MiB total. ',
              ) + (tab?.skipped ? ` 已省略 ${tab.skipped} 帧。` : uiText('退出前可导出记录。')))}
      </div>
      <footer>
        {loaded ? (
          <button
            disabled={exporting}
            onClick={() => {
              setLoaded(undefined);
              setStatus('');
              setStep(null);
              setPlaying(false);
            }}
          >
            {uiText('返回当前文档')}
          </button>
        ) : (
          tab && (
            <>
              <button
                disabled={exporting}
                onClick={() => {
                  tab.paused = !tab.paused;
                  setStatus('');
                  setConfirmClear(false);
                  setStep(null);
                  setPlaying(false);
                  notify();
                }}
              >
                {tab.paused ? uiText('继续记录') : uiText('暂停记录')}
              </button>
              <button
                disabled={exporting || !tab.frames.length}
                onClick={() => {
                  if (!confirmClear) {
                    setConfirmClear(true);
                    return;
                  }
                  tab.frames = [];
                  tab.skipped = 0;
                  setStep(null);
                  setPlaying(false);
                  setConfirmClear(false);
                  setStatus('已清空当前文档的画面');
                  notify();
                }}
              >
                {confirmClear ? uiText('确认清空当前记录') : uiText('清空')}
              </button>
            </>
          )
        )}
        <span />
        <input
          type="file"
          accept="application/json,.json"
          hidden
          ref={file}
          onChange={(e) => {
            const source = e.target.files?.[0];
            if (source) void load(source);
            e.target.value = '';
          }}
        />
        <button disabled={exporting} onClick={() => file.current?.click()}>
          {uiText('打开记录')}
        </button>
        {!loaded && (
          <button disabled={exporting || !current} onClick={() => void exportFile('json')}>
            {uiText('导出记录')}
          </button>
        )}
        {busy === 'video' ? (
          <button onClick={() => abort.current?.abort()}>{uiText('取消导出')}</button>
        ) : (
          <button
            className="primary"
            disabled={exporting || !current || !format}
            title={format ? uiText('本地编码 ') + format : uiText('当前环境无法录制视频')}
            onClick={() => void exportFile('video')}
          >
            {uiText('导出视频')}
          </button>
        )}
      </footer>
    </dialog>
  );
}

export default function HistoryRecorder({ doc, open, onClose, recovery }: Props) {
  const [records] = useState(() => new Records());
  const [, invalidate] = useState(0);
  const visible = useRef(open);
  visible.current = open;
  const notify = () => {
    if (visible.current) invalidate((n) => n + 1);
  };
  useEffect(() => {
    if (!doc || !supported(doc)) return;
    let retry = 0;
    const capture = () => {
      const canvas = document.querySelector<HTMLCanvasElement>('.editor-canvas canvas');
      if (canvas?.dataset.view && canvas.width && canvas.height)
        records.observe(doc, canvas, notify);
      if (!retry && records.get(doc.id).seen !== doc.revision)
        retry = requestAnimationFrame(capture);
    };
    capture();
    return () => cancelAnimationFrame(retry);
  }, [doc?.id, doc?.revision, records]);
  return open ? (
    <Viewer
      key={doc?.id || 'no-tab'}
      doc={doc}
      onClose={onClose}
      records={records}
      recovery={recovery}
      notify={notify}
    />
  ) : null;
}
