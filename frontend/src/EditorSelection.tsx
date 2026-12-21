import { useEffect, useRef } from 'react';
import { t } from './i18n';
import { lengthText, unitName } from './preferences';
import { labels, type Obj, type Point } from './model';
import { copperLayer, onCopperLayer } from './routing';
import { Icon } from './shared';

export type PickSettings = {
  enabled: boolean;
  match: 'touch' | 'contain';
  layer: string;
  net: string;
  includeLocked: boolean;
  chooseOverlap: boolean;
  types: string[];
};
export const defaultPick: PickSettings = {
  enabled: false,
  match: 'contain',
  layer: '',
  net: '',
  includeLocked: true,
  chooseOverlap: false,
  types: [],
};
export function eligible(o: Obj, s: PickSettings) {
  return (
    !s.enabled ||
    ((!s.types.length || s.types.includes(o.type)) &&
      (s.includeLocked || !o.locked) &&
      (!s.layer || (s.layer.endsWith('.Cu') ? onCopperLayer(o, s.layer) : o.layer === s.layer)) &&
      (!s.net || o.net === s.net))
  );
}
type Bounds = [number, number, number, number];
function intersectsLine(box: Bounds, a: Point, b: Point) {
  let lo = 0,
    hi = 1;
  for (const [x, dx, min, max] of [
    [a.x, b.x - a.x, box[0], box[2]],
    [a.y, b.y - a.y, box[1], box[3]],
  ]) {
    if (dx === 0) {
      if (x < min || x > max) return false;
      continue;
    }
    const u = (min - x) / dx,
      v = (max - x) / dx;
    lo = Math.max(lo, Math.min(u, v));
    hi = Math.min(hi, Math.max(u, v));
    if (lo > hi) return false;
  }
  return true;
}
export function inFrame(o: Obj, bounds: number[], a: Point, b: Point, mode: PickSettings['match']) {
  const [x1, y1, x2, y2] = [Math.min(a.x, b.x), Math.min(a.y, b.y), Math.max(a.x, b.x), Math.max(a.y, b.y)];
  const isLine = o.type === 'track' || o.type === 'wire' || o.type === 'silk';
  const r = isLine ? (o.width ?? 0) / 2 : 0;
  const box: Bounds = [x1 - r, y1 - r, x2 + r, y2 + r];
  if (o.pts?.length && isLine) {
    if (mode === 'contain')
      return o.pts.every(([x, y]) => x >= x1 + r && y >= y1 + r && x <= x2 - r && y <= y2 - r);
    return o.pts.some(
      ([x, y], i, pts) => i > 0 && intersectsLine(box, { x, y }, { x: pts[i - 1][0], y: pts[i - 1][1] }),
    );
  }
  if (mode === 'contain')
    return bounds[0] >= x1 + r && bounds[1] >= y1 + r && bounds[2] <= x2 - r && bounds[3] <= y2 - r;
  if (isLine && o.x2 != null && o.y2 != null) return intersectsLine(box, o, { x: o.x2, y: o.y2 });
  return bounds[0] <= x2 && bounds[2] >= x1 && bounds[1] <= y2 && bounds[3] >= y1;
}

export function PickPanel({
  settings,
  change,
  close,
  layers,
  objects,
  pick,
  review,
}: {
  settings: PickSettings;
  change: (s: PickSettings) => void;
  close: () => void;
  layers: string[];
  objects: Obj[];
  pick: (ids: string[]) => void;
  review?: () => void;
}) {
  const patch = (p: Partial<PickSettings>) => change({ ...settings, enabled: true, ...p });
  const types = Array.from(new Set(objects.map((o) => o.type)));
  const nets = Array.from(new Set(objects.flatMap((o) => (o.net ? [o.net] : [])))).sort();
  const hits = objects.filter((o) => eligible(o, settings));
  return (
    <div className="pick-popover">
      <header>
        <b>{t('选择过滤', 'Selection filter')}</b>
        <button title={t('关闭过滤面板', 'Close filter')} onClick={close}>
          <Icon name="ui/x" />
        </button>
      </header>
      <div className="pick-types">
        {types.map((k) => (
          <button
            key={k}
            aria-pressed={settings.types.includes(k)}
            onClick={() =>
              patch({
                types: settings.types.includes(k)
                  ? settings.types.filter((v) => v !== k)
                  : [...settings.types, k],
              })
            }
          >
            {t(labels[k] ?? k)}
          </button>
        ))}
      </div>
      <label>
        {t('图层', 'Layer')}
        <select value={settings.layer} onChange={(e) => patch({ layer: e.target.value })}>
          <option value="">{t('所有可见层', 'All visible layers')}</option>
          {Array.from(new Set(layers.map(copperLayer))).map((v) => (
            <option key={v}>{v}</option>
          ))}
        </select>
      </label>
      <label>
        {t('网络', 'Net')}
        <select value={settings.net} onChange={(e) => patch({ net: e.target.value })}>
          <option value="">{t('全部网络', 'All nets')}</option>
          {nets.map((v) => (
            <option key={v}>{v}</option>
          ))}
        </select>
      </label>
      <label>
        {t('框选', 'Marquee')}
        <select
          value={settings.match}
          onChange={(e) => patch({ match: e.target.value as PickSettings['match'] })}
        >
          <option value="contain">{t('完全包含', 'Contained')}</option>
          <option value="touch">{t('相交', 'Intersecting')}</option>
        </select>
      </label>
      <label>
        <input
          type="checkbox"
          checked={settings.includeLocked}
          onChange={(e) => patch({ includeLocked: e.target.checked })}
        />
        {t('包含锁定对象', 'Include locked objects')}
      </label>
      <label>
        <input
          type="checkbox"
          checked={settings.chooseOverlap}
          onChange={(e) => patch({ chooseOverlap: e.target.checked })}
        />
        {t('重叠时显示候选', 'Ask on overlap')}
      </label>
      <small>
        {t(
          '拖动空白处框选。按住 Shift 添加，Ctrl 点选候选。',
          'Drag to select. Shift adds. Ctrl-click for candidates.',
        )}
      </small>
      <footer>
        <button onClick={() => change(defaultPick)}>{t('重置', 'Reset')}</button>
        <button
          className="primary"
          disabled={!hits.length}
          onClick={() => {
            pick(hits.map((o) => o.id));
            close();
          }}
        >
          {t('选中匹配项', 'Select matches')} · {hits.length}
        </button>
      </footer>
      {review && (
        <button
          onClick={() => {
            close();
            review();
          }}
        >
          {t('复核所选线宽', 'Review selected widths')}
        </button>
      )}
    </div>
  );
}

export function CandidatePicker({
  objects,
  x,
  y,
  close,
  pick,
}: {
  objects: Obj[];
  x: number;
  y: number;
  close: () => void;
  pick: (id: string) => void;
}) {
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.querySelector('button')?.focus({ preventScroll: true });
  }, []);
  return (
    <div
      className="pick-popover overlap-list"
      ref={list}
      style={{ left: x, top: y }}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
          close();
        }
        if (!['ArrowUp', 'ArrowDown'].includes(e.key)) return;
        e.preventDefault();
        const entries = [...e.currentTarget.querySelectorAll('button')];
        const n = entries.indexOf(document.activeElement as HTMLButtonElement);
        entries[(n + entries.length + (e.key === 'ArrowUp' ? -1 : 1)) % entries.length]?.focus();
      }}
    >
      <b>
        {t('选择候选对象', 'Pick an object')} · {objects.length}
      </b>
      {objects.map((o) => (
        <button key={o.id} onClick={() => pick(o.id)}>
          <strong>{o.name || [t(labels[o.type] ?? o.type), o.number].filter(Boolean).join(' ')}</strong>
          <small>
            {[o.net, o.layer, o.width && lengthText(o.width) + ' ' + unitName(), o.id]
              .filter(Boolean)
              .join(' · ')}
          </small>
        </button>
      ))}
      <button onClick={close}>{t('取消', 'Cancel')} Esc</button>
    </div>
  );
}
