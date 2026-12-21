import { LayerCount } from './LayerCount';
import { t as uiText } from './i18n';
import { useEffect, useState } from 'react';
import { request, saveFile } from './bridge';
import type { Brief } from './briefModel';
import { Dialog, Diagnostics } from './shared';
import { type Doc, type Workspace, type Diagnostic } from './model';

type Mode = 'netlist' | 'pcb' | 'bom' | 'export';
const titles = {
  export: '原理图输出',
  netlist: '电气网表',
  pcb: '传递到 PCB',
  bom: '物料清单',
};
type Net = { name: string; pins: { reference: string; pin: string }[] };
type Bom = { value: string; component_id: string; quantity: number; references: string[] };
type Report = { nets?: Net[]; items?: Bom[]; valid?: boolean; diagnostics?: Diagnostic[] };
export function ExchangeDialog({
  mode,
  doc,
  workspace,
  close,
  refresh,
  openBoard,
  focusAdded,
}: {
  focusAdded: (doc: Doc, ids: string[]) => void;
  mode: Mode;
  doc: Doc;
  workspace: Workspace;
  close: () => void;
  refresh: () => void;
  openBoard: (operation: () => Promise<Workspace>) => Promise<void>;
}) {
  const [report, setReport] = useState<Report>(),
    [message, setMessage] = useState(''),
    [busy, setBusy] = useState(false);
  const boards = workspace.documents.filter(
    (b) =>
      b.kind === 'pcb' &&
      !b.read_only &&
      ((Boolean(b.data.source_sheet) &&
        [doc.data.design_id, doc.path, doc.id].includes(b.data.source_sheet as string)) ||
        (!b.data.detached &&
          !b.data.source_sheet &&
          b.data.objects.some(
            (f) => f.source_instance && doc.data.objects.some((o) => o.id === f.source_instance),
          ))),
  );
  const fab = (doc.data.design_brief as Brief | undefined)?.items?.manufacturing;
  const inherited = typeof fab?.layer_count === 'number' ? fab.layer_count : undefined;
  const locked = inherited != null && fab?.state === 'required';
  const [selected, resize] = useState<number>();
  const count = (locked ? inherited : selected ?? inherited) ?? 2;
  const [boardId, chooseBoard] = useState(boards[0]?.id || '');
  const [eco, setEco] = useState<{
    sheet_revision: number;
    board_revision: number;
    changes: { reference: string; action: string }[];
    warnings: string[];
  } | null>(null);
  const boardRevision = boards.find((b) => b.id === boardId)?.revision;
  const [retry, reload] = useState(0);
  useEffect(() => {
    let active = true;
    setEco(null);
    setMessage('');
    if (mode === 'pcb' && boardId) {
      request<NonNullable<typeof eco>>('sheet.eco', {
        document_id: doc.id,
        expected_revision: doc.revision,
        board_id: boardId,
        board_revision: boardRevision,
      })
        .then((r) => {
          if (active) setEco(r);
        })
        .catch((e) => {
          if (active) setMessage(String(e));
        });
    }
    return () => {
      active = false;
    };
  }, [mode, boardId, doc.id, doc.revision, boardRevision, retry]);
  const [format, setFormat] = useState('kicad');
  useEffect(() => {
    let current = true;
    setReport(undefined);
    if (mode !== 'export')
      request<Report>(mode === 'bom' ? 'sheet.bom' : 'sheet.netlist', { document_id: doc.id })
        .then((r) => {
          if (current) setReport(r);
        })
        .catch((e) => {
          if (current) setMessage(String(e));
        });
    return () => {
      current = false;
    };
  }, [doc.id, doc.revision, mode, retry]);
  async function act() {
    setBusy(true);
    setMessage('');
    try {
      const params = { document_id: doc.id, expected_revision: doc.revision };
      if (mode === 'export') {
        const ext = (
          { kicad: '.kicad_sch', svg: '.svg', pdf: '.pdf', erc: '-ERC.json' } as Record<
            string,
            string
          >
        )[format];
        const path = await saveFile(doc.name.replace(/\.[^.]+$/, '') + ext);
        if (path) {
          await request('sheet.export', { ...params, format, path });
          setMessage(uiText('已保存 ') + path);
        }
      } else if (mode === 'pcb') {
        await openBoard(async () => {
          const result = await (boardId
            ? request<Workspace>('sheet.apply_eco', {
                ...params,
                board_id: boardId,
                board_revision: eco?.board_revision,
              })
            : request<Workspace>('sheet.to_pcb', {
                ...params,
                ...(count !== 2 || inherited != null ? { layer_count: count } : {}),
              }));
          const target = result.documents.find((b) => b.id === result.active);
          const added = new Set(
            eco?.changes.filter((c) => c.action === 'add').map((c) => c.reference),
          );
          if (target && boardId && added.size) {
            const ids = target.data.objects
              .filter((o) => o.type === 'footprint' && o.name && added.has(o.name))
              .map((o) => o.id);
            if (ids.length) focusAdded(target, ids);
          }
          return result;
        });
        close();
      } else {
        const path = await saveFile(
          doc.name.split('.')[0] + (mode === 'bom' ? '-BOM' : '-netlist') + '.json',
        );
        if (path) {
          await request('sheet.' + mode, { ...params, path });
          setMessage(uiText('已保存 ') + path);
        }
      }
    } catch (e) {
      setMessage(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog
      title={titles[mode]}
      close={() => {
        if (!busy) close();
      }}
      wide
    >
      <div className="exchange-content">
        {mode === 'export' ? (
          <label>
            {uiText('输出格式')}
            <select value={format} onChange={(e) => setFormat(e.target.value)}>
              <option value="kicad">{uiText('KiCad 原理图')}</option>
              <option value="pdf">{uiText('PDF 图纸')}</option>
              <option value="svg">{uiText('SVG 图纸')}</option>
              <option value="erc">{uiText('电气规则检查报告 (JSON)')}</option>
            </select>
          </label>
        ) : mode === 'bom' ? (
          <table>
            <thead>
              <tr>
                <th>{uiText('器件')}</th>
                <th>{uiText('位号')}</th>
                <th>{uiText('数量')}</th>
              </tr>
            </thead>
            <tbody>
              {report?.items?.map((b, i) => (
                <tr key={i}>
                  <td>{b.value || b.component_id || uiText('未绑定')}</td>
                  <td>{b.references.join(', ')}</td>
                  <td>{b.quantity}</td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : (
          <>
            {mode === 'pcb' && (
              <>
                <label>
                  {uiText('目标 PCB')}
                  <select
                    value={boardId}
                    disabled={busy}
                    onChange={(e) => {
                      setEco(null);
                      chooseBoard(e.target.value);
                    }}
                  >
                    {boards.map((b) => (
                      <option key={b.id} value={b.id}>
                        {b.name}
                      </option>
                    ))}
                    <option value="">{uiText('新建 PCB 文档')}</option>
                  </select>
                </label>
                {!boardId && <LayerCount count={count} resize={resize} disabled={locked} />}
                {boardId ? (
                  <section className="wb-eco">
                    <div className="wb-between">
                      <b>
                        {doc.name} · R{doc.revision} → {boards.find((b) => b.id === boardId)?.name}{' '}
                        · R{boardRevision}
                      </b>
                      <button
                        disabled={busy}
                        onClick={() => {
                          refresh();
                          reload((n) => n + 1);
                        }}
                      >
                        {uiText('重新预览', 'Refresh preview')}
                      </button>
                    </div>
                    {eco ? (
                      <>
                        <strong>
                          {uiText('工程变更 ·')} {eco.changes.length} {uiText('项')}
                        </strong>
                        {(['add', 'update', 'remove'] as const).map((action) => {
                          const rows = eco.changes.filter((c) => c.action === action);
                          return (
                            rows.length > 0 && (
                              <div key={action} data-action={action}>
                                <b>
                                  {uiText({ add: '添加', remove: '移除', update: '更新' }[action])}{' '}
                                  · {rows.length}
                                </b>
                                <span>{rows.map((c) => c.reference).join('  ·  ')}</span>
                              </div>
                            )
                          );
                        })}
                        {eco.changes.some((c) => c.action === 'add') && (
                          <p>
                            {uiText(
                              '同步后选中新增封装，请核对位置、飞线与规则。',
                              'After sync, review placement, airwires and rules for the selected new footprints.',
                            )}
                          </p>
                        )}
                        {!eco.changes.length && (
                          <p>{uiText('图纸与板图已同步。', 'Schematic and board are in sync.')}</p>
                        )}
                        {eco.warnings.map((w) => (
                          <p role="alert" key={w}>
                            {w}
                          </p>
                        ))}
                      </>
                    ) : (
                      !message && <p>{uiText('正在读取工程变更…')}</p>
                    )}
                  </section>
                ) : (
                  <p>{uiText('按引脚映射生成 PCB，封装按行排布，焊盘继承原理图网络。')}</p>
                )}
              </>
            )}
            <table>
              <thead>
                <tr>
                  <th>{uiText('网络')}</th>
                  <th>{uiText('连接引脚')}</th>
                </tr>
              </thead>
              <tbody>
                {report?.nets?.map((n, i) => (
                  <tr key={i}>
                    <td>{n.name}</td>
                    <td>{n.pins.map((p) => p.reference + '-' + p.pin).join(', ')}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            {report?.diagnostics?.length ? <Diagnostics items={report.diagnostics} /> : null}
          </>
        )}
        {message && <p role="status">{message}</p>}
        <div className="dialog-actions">
          <button disabled={busy} onClick={close}>
            {uiText('关闭')}
          </button>
          <button
            className="primary"
            onClick={act}
            disabled={
              busy ||
              (mode === 'pcb' &&
                (!report?.valid ||
                  (Boolean(boardId) &&
                    (!eco ||
                      eco.sheet_revision !== doc.revision ||
                      eco.board_revision !== boardRevision ||
                      !eco.changes.length))))
            }
          >
            {mode === 'export'
              ? uiText('导出文件')
              : mode === 'pcb'
                ? boardId
                  ? uiText('应用变更')
                  : uiText('生成 PCB')
                : uiText('导出 JSON')}
          </button>
        </div>
      </div>
    </Dialog>
  );
}
