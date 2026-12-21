import { useState } from 'react';
import { t } from './i18n';
import { Dialog } from './shared';
import { type Doc, MM } from './model';
import { request } from './bridge';
import { markHistoryEdit } from './HistoryRecorderData';
import { LayerCount } from './LayerCount';
import {
  copperKey,
  copperNames,
  defaultThickness,
  isCopper,
  layerColor,
  layerTitle,
  positionsNm,
  stackNames,
  type CopperRow,
} from './stackup';
import './stackup.css';

type Props = {
  doc: Doc;
  close: () => void;
  refresh: () => Promise<unknown>;
  notify: (s: string) => void;
};
type Report = { layer_count: number; revision: number; committed: boolean };
export function StackupEditor({ doc, close, refresh, notify }: Props) {
  // Freeze both the base and its revision for optimistic concurrency.
  const [base] = useState(doc);
  const data = base.data;
  const original = copperNames(data);
  const [count, setCount] = useState(original.length);
  const [thickness, setThickness] = useState(
    (data.board_thickness_nm ?? defaultThickness(count)) / MM,
  );
  const [even, setEven] = useState(
    !data.layers?.some((l) => typeof l === 'object' && l.z_nm != null),
  );
  const [rows, setRows] = useState<Record<string, CopperRow>>(() =>
    Object.fromEntries(
      (data.layers ?? [])
        .filter((l): l is CopperRow => typeof l === 'object' && isCopper(l.name))
        .map((l) => [copperKey(layerTitle(l)), l]),
    ),
  );
  const [busy, setBusy] = useState(false),
    [error, fail] = useState(''),
    [status, report] = useState('');
  const locked = base.read_only || !!data.imported_kicad;
  const names = stackNames(count);
  const defaults = data.rules?.stackup;
  const z = positionsNm({ board_thickness_nm: Math.round(thickness * MM) }, names);
  const at = (i: number) => (even || !i || i === count - 1 ? z[i] : (rows[names[i]]?.z_nm ?? z[i]));
  const cu = (i: number) => rows[names[i]]?.copper_nm ?? defaults?.thickness ?? 35000;
  const er = (i: number) => rows[names[i]]?.er ?? defaults?.er ?? 4.3;
  function reset() {
    fail('');
    report('');
  }
  function resize(n: number) {
    if (n === count) return;
    reset();
    const floor = defaultThickness(n) / MM;
    if (thickness === defaultThickness(count) / MM || (thickness < floor && floor > 1.6))
      setThickness(floor);
    setCount(n);
    setEven(true);
  }
  function patch(name: string, changes: Partial<CopperRow>) {
    reset();
    setRows({ ...rows, [name]: { ...rows[name], name, ...changes } });
  }
  async function send(preview: boolean) {
    setBusy(true);
    reset();
    try {
      const layers = names.map((name, i) => {
        const row = {
          ...rows[name],
          name,
          role: rows[name]?.role ?? 'signal',
          copper_nm: cu(i),
          er: er(i),
        };
        if (even) delete row.z_nm;
        else row.z_nm = at(i);
        return row;
      });
      const result = await request<Report>('board.set_stackup', {
        document_id: base.id,
        expected_revision: base.revision,
        preview,
        layers: [...layers, ...(data.layers ?? []).filter((l) => !isCopper(layerTitle(l)))],
        layer_count: count,
        board_thickness_nm: Math.round(thickness * MM),
      });
      if (preview) {
        report(
          t('叠层与图层引用校验通过', 'Layer stack and references validated') +
            ' · ' +
            result.layer_count +
            'L',
        );
        return;
      }
      if (result.committed) markHistoryEdit(base.id, result.revision, 'board.set_stackup');
      await refresh();
      notify(t('当前叠层', 'Current stack') + ' · ' + result.layer_count + 'L');
      close();
    } catch (e) {
      fail(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog wide title={t('叠层管理', 'Layer stack')} close={() => !busy && close()}>
      <form
        className="stack-form"
        onSubmit={(e) => {
          e.preventDefault();
          void send(false);
        }}
      >
        <fieldset disabled={busy || locked}>
          <div className="stack-tools">
            <LayerCount count={count} resize={resize} />
            <label>
              {t('板厚', 'Board thickness')} (mm)
              <input
                required
                type="number"
                step="any"
                min="0.000001"
                max="100"
                value={thickness || ''}
                onChange={(e) => {
                  reset();
                  setThickness(Number(e.target.value));
                }}
              />
            </label>
            <label>
              <input
                type="checkbox"
                checked={even}
                disabled={count < 3}
                onChange={(e) => {
                  reset();
                  setEven(e.target.checked);
                }}
              />
              {t('等距分布', 'Even spacing')}
            </label>
          </div>
          <div className="stack-figure" aria-label={t('铜层截面', 'Copper section')}>
            {names.map((n, i) => (
              <i
                key={n}
                title={n + ' · ' + at(i) / MM + ' mm'}
                style={{
                  left: (thickness ? (at(i) / (thickness * MM)) * 100 : 0) + '%',
                  background: rows[n]?.color || layerColor(n),
                }}
              />
            ))}
          </div>
          <div className="stack-table">
            <table>
              <thead>
                <tr>
                  <th>#</th>
                  <th>{t('铜层', 'Copper')}</th>
                  <th>{t('用途', 'Role')}</th>
                  <th>{t('铜厚', 'Copper')} (µm)</th>
                  <th>Z (mm)</th>
                  <th>ΔZ (µm)</th>
                  <th>εr</th>
                </tr>
              </thead>
              <tbody>
                {names.map((n, i) => (
                  <tr key={n}>
                    <td>{i + 1}</td>
                    <td>
                      <i style={{ background: rows[n]?.color || layerColor(n) }} />
                      {n}
                    </td>
                    <td>
                      <select
                        aria-label={n + ' ' + t('用途', 'Role')}
                        value={rows[n]?.role ?? 'signal'}
                        onChange={(e) => patch(n, { role: e.target.value as CopperRow['role'] })}
                      >
                        <option value="signal">{t('信号', 'Signal')}</option>
                        <option value="ground">{t('地', 'Ground')}</option>
                        <option value="power">{t('电源', 'Power')}</option>
                        <option value="mixed">{t('混合', 'Mixed')}</option>
                      </select>
                    </td>
                    <td>
                      <input
                        aria-label={n + ' ' + t('铜厚', 'Copper thickness')}
                        required
                        type="number"
                        min="0.001"
                        max="1000"
                        step="any"
                        value={cu(i) / 1000 || ''}
                        onChange={(e) =>
                          patch(n, { copper_nm: Math.round(Number(e.target.value) * 1000) })
                        }
                      />
                    </td>
                    <td>
                      <input
                        aria-label={n + ' Z'}
                        type="number"
                        min="0"
                        step="any"
                        max={thickness}
                        readOnly={even || !i || i === count - 1}
                        value={at(i) / MM}
                        onChange={(e) =>
                          patch(n, { z_nm: Math.round(Number(e.target.value) * MM) })
                        }
                      />
                    </td>
                    <td>{i ? (at(i) - at(i - 1)) / 1000 : '—'}</td>
                    <td>
                      {i ? (
                        <input
                          aria-label={n + ' εr'}
                          required
                          type="number"
                          min="1"
                          max="20"
                          step="any"
                          value={er(i) || ''}
                          onChange={(e) => patch(n, { er: Number(e.target.value) })}
                        />
                      ) : (
                        '—'
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </fieldset>
        <div className="stack-note">
          {locked
            ? t('当前叠层只读。', 'Read-only stack.')
            : t(
                'εr 对应上方介质。等距参数供设计估算，投板前请按板厂叠层表核对。',
                'εr describes the dielectric above each layer. Verify estimated parameters against the fabricator’s stack.',
              )}
          {count < original.length && (
            <strong>
              {' '}
              {t(
                '减层会检查已有图元和规则引用。',
                'Removing layers checks object and rule references.',
              )}
            </strong>
          )}
          {count % 2 === 1 && (
            <strong>
              {' '}
              {t(
                '原文件为奇数层，请先选择偶数层再应用。',
                'Choose an even layer count to update this legacy stack.',
              )}
            </strong>
          )}
          {error && <div role="alert">{error}</div>}
          {status && <div role="status">{status}</div>}
        </div>
        <footer>
          <button type="button" disabled={busy} onClick={close}>
            {t('关闭', 'Close')}
          </button>
          {!locked && (
            <>
              <button
                type="button"
                disabled={busy || count % 2 !== 0}
                onClick={() => void send(true)}
              >
                {t('校验叠层', 'Validate stack')}
              </button>
              <button className="primary" disabled={busy || count % 2 !== 0}>
                {t('应用叠层', 'Apply stack')}
              </button>
            </>
          )}
        </footer>
      </form>
    </Dialog>
  );
}
