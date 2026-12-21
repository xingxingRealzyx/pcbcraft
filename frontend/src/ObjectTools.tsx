import { t } from './i18n';
import { useState } from 'react';
import { MM, mm, type Doc, type Obj } from './model';
import { Dialog } from './shared';
type Props = {
  doc: Doc;
  close: () => void;
  run: (method: string, p: Record<string, unknown>) => Promise<unknown>;
  notify: (s: string) => void;
};
export function PadArray({
  doc,
  layer,
  pad,
  close,
  run,
  notify,
}: Props & { layer: string; pad?: Obj }) {
  const used = new Set(
      doc.data.objects.filter((o) => o.type === 'pad').map((o) => String(o.number)),
    ),
    [values, setValues] = useState<Record<string, string>>({
      rows: '4',
      columns: '2',
      first: String(Math.max(0, ...Array.from(used).map((n) => +n || 0)) + 1),
      x: mm(pad?.x),
      y: mm(pad?.y),
      pitchX: '5.4',
      pitchY: '-1.27',
      w: mm(pad?.w || 1_850_000),
      h: mm(pad?.h || 640_000),
    }),
    [order, setOrder] = useState('column'),
    [error, setError] = useState(''),
    [busy, setBusy] = useState(false);
  const fields = [
    ['rows', t('行数', 'Rows'), 1],
    ['columns', t('列数', 'Columns'), 1],
    ['first', t('起始编号', 'First number'), 0],
    ['x', t('原点 X (mm)', 'Origin X (mm)')],
    ['y', t('原点 Y (mm)', 'Origin Y (mm)')],
    ['pitchX', t('列间距 (mm)', 'Column pitch (mm)')],
    ['pitchY', t('行间距 (mm)', 'Row pitch (mm)')],
    ['w', t('焊盘宽度 (mm)', 'Pad width (mm)'), 0.000001],
    ['h', t('焊盘高度 (mm)', 'Pad height (mm)'), 0.000001],
  ] as const;
  async function submit() {
    setBusy(true);
    setError('');
    try {
      const n = Object.fromEntries(Object.entries(values).map(([k, v]) => [k, Number(v)]));
      if (
        !Object.values(n).every(Number.isFinite) ||
        !Number.isInteger(n.rows) ||
        !Number.isInteger(n.columns) ||
        !Number.isInteger(n.first) ||
        n.rows < 1 ||
        n.columns < 1 ||
        n.rows * n.columns > 1024
      )
        throw Error(
          t(
            '行列数必须为正整数，单次数量最多为 1,024。',
            'Use positive whole numbers of rows and columns, up to 1,024 pads.',
          ),
        );
      if ((n.rows > 1 && !n.pitchY) || (n.columns > 1 && !n.pitchX))
        throw Error(t('多个焊盘需使用非零间距。', 'Set a nonzero pitch for multiple pads.'));
      const objects = Array.from({ length: n.rows * n.columns }, (_, i) => {
        const c = order === 'row' ? i % n.columns : Math.floor(i / n.rows),
          r =
            order === 'row'
              ? Math.floor(i / n.columns)
              : order === 'serpentine' && c % 2
                ? n.rows - 1 - (i % n.rows)
                : i % n.rows,
          number = String(n.first + i);
        if (used.has(number)) throw Error(t('已有焊盘编号 ', 'Pad number in use') + number);
        return {
          type: 'pad',
          number,
          x: Math.round((n.x + c * n.pitchX) * MM),
          y: Math.round((n.y + r * n.pitchY) * MM),
          w: Math.round(n.w * MM),
          h: Math.round(n.h * MM),
          layer: pad?.layer || layer,
          ...(pad?.rotation ? { rotation: pad.rotation } : {}),
        };
      });
      await run('object.add_many', { objects });
      close();
      notify(t('已放置 ', 'Placed') + objects.length + t(' 个焊盘', 'pads'));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog title={t('焊盘阵列', 'Pad array')} close={close}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <div className="dialog-body">
          <div className="field-grid">
            {fields.map(([k, t, min]) => (
              <label key={k}>
                {t}
                <input
                  required
                  type="number"
                  min={min}
                  step={['rows', 'columns', 'first'].includes(k) ? '1' : 'any'}
                  value={values[k]}
                  onChange={(e) => setValues({ ...values, [k]: e.target.value })}
                />
              </label>
            ))}
            <label>
              {t('编号顺序', 'Numbering')}
              <select value={order} onChange={(e) => setOrder(e.target.value)}>
                <option value="column">{t('按列编号', 'By column')}</option>
                <option value="row">{t('按行编号', 'By row')}</option>
                <option value="serpentine">{t('蛇形按列编号', 'Serpentine by column')}</option>
              </select>
            </label>
          </div>
          {error && <p className="alert">{error}</p>}
        </div>
        <footer>
          <button type="button" onClick={close}>
            {t('取消', 'Cancel')}
          </button>
          <button className="primary" disabled={busy}>
            {t('放置焊盘阵列', 'Place pad array')}
          </button>
        </footer>
      </form>
    </Dialog>
  );
}
export function PortTable({ doc, close, run, notify }: Props) {
  const pin = doc.kind === 'schlib',
    noun = pin ? t('引脚', 'Pin') : t('焊盘', 'Pad'),
    objects = doc.data.objects.filter((o) => o.type === (pin ? 'pin' : 'pad')),
    fields = pin
      ? ['number', 'name', 'electrical_type', 'x', 'y']
      : ['number', 'name', 'x', 'y', 'w', 'h', 'layer'];
  const titles: Record<string, string> = {
      number: t('编号', 'Number'),
      name: t('名称', 'Name'),
      electrical_type: t('电气类型', 'Electrical type'),
      x: 'X (mm)',
      y: 'Y (mm)',
      w: t('宽 (mm)', 'Width (mm)'),
      h: t('高 (mm)', 'Height (mm)'),
      layer: t('图层', 'Layer'),
    },
    num = new Set(['x', 'y', 'w', 'h']);
  const [changes, setChanges] = useState<Record<string, Record<string, string>>>({}),
    [error, setError] = useState(''),
    [busy, setBusy] = useState(false);
  async function submit() {
    setError('');
    setBusy(true);
    try {
      const updates = Object.entries(changes).map(([id, c]) => {
        const o = objects.find((o) => o.id === id)!;
        const delta: Record<string, unknown> = {};
        for (const [k, v] of Object.entries(c)) {
          if (num.has(k)) {
            if (!v.trim() || !Number.isFinite(Number(v)))
              throw Error(t('几何属性需要有效的毫米数值', 'Enter valid dimensions in millimetres'));
            delta[k] = Math.round(Number(v) * MM);
            if (k === 'x' && o.x2 !== undefined) delta.x2 = o.x2 + Number(delta.x) - o.x;
            if (k === 'y' && o.y2 !== undefined) delta.y2 = o.y2 + Number(delta.y) - o.y;
          } else delta[k] = v.trim();
        }
        return { id, changes: delta };
      });
      if (updates.length) await run('object.update_many', { updates });
      close();
      if (updates.length)
        notify(
          t(
            '已更新 ' + updates.length + ' 个' + noun,
            'Updated ' + updates.length + ' ' + (pin ? 'pins' : 'pads'),
          ),
        );
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog title={noun + t('管理器', ' manager')} wide close={close}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <div className="dialog-body">
          <div className="table-scroll">
            <table className="port-table">
              <thead>
                <tr>
                  {fields.map((k) => (
                    <th key={k}>{titles[k]}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {objects.map((o) => (
                  <tr key={o.id}>
                    {fields.map((k) => (
                      <td key={k}>
                        <input
                          aria-label={String(o.number) + ' ' + titles[k]}
                          readOnly={doc.read_only}
                          value={
                            changes[o.id]?.[k] ??
                            (num.has(k) ? mm(Number(o[k])) : String(o[k] ?? ''))
                          }
                          onChange={(e) =>
                            setChanges({
                              ...changes,
                              [o.id]: { ...changes[o.id], [k]: e.target.value },
                            })
                          }
                        />
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          {!objects.length && (
            <div className="empty compact">
              {t(
                '当前图元中没有' + noun + '。',
                pin ? 'This symbol has no pins.' : 'This footprint has no pads.',
              )}
            </div>
          )}
          {error && <p className="alert">{error}</p>}
        </div>
        <footer>
          <button type="button" onClick={close}>
            {t('关闭', 'Close')}
          </button>
          <button className="primary" disabled={!Object.keys(changes).length || busy}>
            {t('应用更改', 'Apply changes')}
          </button>
        </footer>
      </form>
    </Dialog>
  );
}
