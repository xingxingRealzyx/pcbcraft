import { t as uiText } from './i18n';
import { useEffect, useMemo, useState } from 'react';
import { request, openFile } from './bridge';
import StepSolid from './StepSolid';
import { facets, type Doc, type Facet } from './model';
import { DataRow, Diagnostics, Dialog, Icon } from './shared';

type Row = Record<string, number>;
type Channel = { key: string; unit: string; quantity: string };
function curveNumber(n: number) {
  return Number(n.toPrecision(4)).toLocaleString('en-US', { maximumFractionDigits: 5 });
}
function Chart({ rows, p }: { rows: Row[]; p: any }) {
  const channels = (p.channels || []) as Channel[],
    axis = p.axis || {},
    log = p.axis_scale === 'log10';
  if (!rows.length || !channels.length || !axis.key)
    return <div className="empty">{uiText('资源没有可绘制的采样点')}</div>;
  const x = (v: number) => (log ? Math.log10(v) : v),
    xs = rows.map((r) => x(+r[axis.key])),
    lo = Math.min(...xs),
    hi = Math.max(...xs);
  return (
    <div className="charts">
      {channels.map((c, i) => {
        const vals = rows.map((r) => Number(r[c.key])),
          min = Math.min(...vals),
          max = Math.max(...vals),
          color = i % 2 ? '#ac6431' : '#286f91';
        const px = (v: number) => 60 + (462 * (v - lo)) / (hi - lo || 1),
          py = (v: number) => 79 - (55 * (v - min)) / (max - min || 1);
        return (
          <div className="plot" key={c.key}>
            <div className="plot-title">
              <i style={{ background: color }} />
              {c.quantity} <code>{c.unit}</code>
            </div>
            <svg viewBox="0 0 544 105" role="img" aria-label={c.quantity + ' vs ' + axis.quantity}>
              {[0, 0.5, 1].map((t) => (
                <g key={t}>
                  <line x1="60" x2="522" y1={79 - 55 * t} y2={79 - 55 * t} stroke="#dce1e5" />
                  <text x="54" y={83 - 55 * t} textAnchor="end">
                    {curveNumber(min + t * (max - min))}
                  </text>
                </g>
              ))}
              {[0, 0.25, 0.5, 0.75, 1].map((t) => (
                <g key={t}>
                  <line y1="24" y2="79" x1={60 + 462 * t} x2={60 + 462 * t} stroke="#e1e5e8" />
                  <text x={60 + 462 * t} y="96" textAnchor="middle">
                    {curveNumber(log ? 10 ** (lo + t * (hi - lo)) : lo + t * (hi - lo))}
                  </text>
                </g>
              ))}
              <polyline
                fill="none"
                stroke={color}
                strokeWidth="2"
                points={rows.map((r, j) => px(xs[j]) + ',' + py(+r[c.key])).join(' ')}
              />
            </svg>
            <div className="axis-caption">
              {axis.quantity} ({axis.unit}){log ? ' · log₁₀' : ''}
            </div>
          </div>
        );
      })}
    </div>
  );
}
function Geometry({ g, facet }: { g: any; facet: Facet }) {
  if (!g) return null;
  const symbol = facet === 'symbol',
    items = symbol ? g.pins || [] : g.pads || [],
    b = g.body?.bounds_xy,
    sz = g.outline_size_mm;
  const pts: number[][] = symbol
    ? items.flatMap((p: any) => [p.connection_xy, p.body_xy])
    : items.flatMap((p: any) => [
        [p.xy_mm[0] - p.size_mm[0] / 2, p.xy_mm[1] - p.size_mm[1] / 2],
        [p.xy_mm[0] + p.size_mm[0] / 2, p.xy_mm[1] + p.size_mm[1] / 2],
      ]);
  if (b) pts.push([b[0], b[1]], [b[2], b[3]]);
  if (sz) pts.push([-sz[0] / 2, -sz[1] / 2], [sz[0] / 2, sz[1] / 2]);
  if (!pts.length) return null;
  const xl = Math.min(...pts.map((p) => p[0])),
    xr = Math.max(...pts.map((p) => p[0])),
    yb = Math.min(...pts.map((p) => p[1])),
    yt = Math.max(...pts.map((p) => p[1])),
    pad = Math.max(xr - xl, yt - yb) * 0.17 || 1;
  return (
    <div className={'geo-preview ' + (symbol ? '' : 'dark')}>
      <svg
        role="img"
        aria-label={symbol ? uiText('符号引脚图') : uiText('俯视封装焊盘图')}
        viewBox={[xl - pad, -yt - pad, xr - xl + 2 * pad, yt - yb + 2 * pad].join(' ')}
      >
        {symbol && b && (
          <rect
            x={b[0]}
            y={-b[3]}
            width={b[2] - b[0]}
            height={b[3] - b[1]}
            stroke="#3f635e"
            strokeWidth=".09"
            fill="#f6f2da"
          />
        )}
        {!symbol && sz && (
          <rect
            x={-sz[0] / 2}
            y={-sz[1] / 2}
            width={sz[0]}
            height={sz[1]}
            stroke="#decf99"
            strokeWidth=".09"
            fill="none"
          />
        )}
        {items.map((p: any) =>
          symbol ? (
            <g key={p.id}>
              <line
                x1={p.connection_xy[0]}
                y1={-p.connection_xy[1]}
                x2={p.body_xy[0]}
                y2={-p.body_xy[1]}
                stroke="#426d69"
                strokeWidth=".08"
              />
              <circle cx={p.connection_xy[0]} cy={-p.connection_xy[1]} r=".10" fill="#426d69" />
              <text
                x={p.body_xy[0] + (p.body_xy[0] < 0 ? 0.2 : -0.2)}
                y={-p.body_xy[1] + 0.16}
                textAnchor={p.body_xy[0] < 0 ? 'start' : 'end'}
                fontSize=".49"
                fill="#263d3d"
              >
                {p.name}
              </text>
              <text
                x={(p.connection_xy[0] + p.body_xy[0]) / 2}
                y={-p.body_xy[1] - 0.17}
                textAnchor="middle"
                fontSize=".45"
                fill="#45616a"
              >
                {p.id}
              </text>
            </g>
          ) : (
            <g key={p.id}>
              <rect
                x={p.xy_mm[0] - p.size_mm[0] / 2}
                y={-p.xy_mm[1] - p.size_mm[1] / 2}
                width={p.size_mm[0]}
                height={p.size_mm[1]}
                rx=".08"
                fill="#bd7757"
              />
              <text
                x={p.xy_mm[0]}
                y={-p.xy_mm[1] + 0.13}
                textAnchor="middle"
                fontSize=".36"
                fill="white"
              >
                {p.id}
              </text>
            </g>
          ),
        )}
      </svg>
    </div>
  );
}
type V3 = [number, number, number];
function parseStep(text: string): [V3, V3][] {
  const pts = new Map<string, V3>(),
    verts = new Map<string, string>(),
    edges: [string, string][] = [];
  for (const m of text.matchAll(
    /#(\d+)\s*=\s*(CARTESIAN_POINT|VERTEX_POINT|EDGE_CURVE)\s*\(([^;]+)\);/gi,
  )) {
    if (m[2] === 'CARTESIAN_POINT') {
      const xyz = m[3]
        .match(/\(([^()]+)\)\s*$/)?.[1]
        .split(',')
        .map(Number);
      if (xyz?.length === 3 && xyz.every(Number.isFinite)) pts.set(m[1], xyz as V3);
    } else {
      const refs = Array.from(m[3].matchAll(/#(\d+)/g), (r) => r[1]);
      if (m[2] === 'VERTEX_POINT') verts.set(m[1], refs[0]);
      else edges.push([refs[0], refs[1]]);
    }
  }
  return edges.flatMap(([a, b]) => {
    const p = pts.get(verts.get(a) || ''),
      q = pts.get(verts.get(b) || '');
    return p && q ? [[p, q] as [V3, V3]] : [];
  });
}
function Body({ step }: { step: string }) {
  const edges = useMemo(() => parseStep(step || ''), [step]),
    [angle, setAngle] = useState([-0.57, 0.84]);
  const project = ([x, y, z]: V3) => {
    const u = x * Math.cos(angle[0]) - y * Math.sin(angle[0]),
      v = x * Math.sin(angle[0]) + y * Math.cos(angle[0]);
    return [
      u,
      -(v * Math.cos(angle[1]) + z * Math.sin(angle[1])),
      v * Math.sin(angle[1]) - z * Math.cos(angle[1]),
    ];
  };
  const p = edges.map(([a, b]) => [project(a), project(b)]).sort((a, b) => a[0][2] - b[0][2]),
    points = p.flat(),
    widths = points.map((e) => e[0]),
    heights = points.map((e) => e[1]);
  if (!p.length) return <div className="empty">{uiText('此 STEP 没有可预览的边线')}</div>;
  const xmin = Math.min(...widths),
    xmax = Math.max(...widths),
    ymin = Math.min(...heights),
    ymax = Math.max(...heights),
    pad = Math.max(xmax - xmin, ymax - ymin) * 0.14 || 1;
  return (
    <div className="geo-preview body-view" title={uiText('拖动旋转 STEP 视图')}>
      <svg
        role="img"
        aria-label={uiText('可旋转 STEP 边线模型')}
        viewBox={[xmin - pad, ymin - pad, xmax - xmin + 2 * pad, ymax - ymin + 2 * pad].join(' ')}
        onPointerDown={(e) => e.currentTarget.setPointerCapture(e.pointerId)}
        onPointerMove={(e) => {
          if (e.currentTarget.hasPointerCapture(e.pointerId))
            setAngle((a) => [a[0] + e.movementX * 0.012, a[1] + e.movementY * 0.012]);
        }}
      >
        {p.map(([a, b], i) => (
          <line
            key={i}
            x1={a[0]}
            y1={a[1]}
            x2={b[0]}
            y2={b[1]}
            stroke={i > p.length * 0.5 ? '#e1ddd1' : '#84969b'}
            strokeWidth=".025"
          />
        ))}
      </svg>
      <small>{uiText('STEP 边线 · 拖动旋转')}</small>
    </div>
  );
}
export function ComponentView({
  doc,
  facet,
  setFacet,
  refresh,
  notify,
  componentId,
  instanceId,
}: {
  doc: Doc;
  facet: Facet;
  setFacet: (f: Facet) => void;
  refresh: () => Promise<void>;
  notify: (s: string) => void;
  componentId?: string;
  instanceId?: string;
}) {
  const [result, setResult] = useState<any>(null),
    [error, setError] = useState(''),
    [bind, setBind] = useState(false),
    [propsText, setPropsText] = useState('{}'),
    [query, setQuery] = useState(''),
    [sample, setSample] = useState<any>(null),
    [showData, setShowData] = useState(false);
  const target = {
    document_id: doc.id,
    ...(instanceId
      ? { instance_id: instanceId }
      : componentId
        ? { component_id: componentId }
        : {}),
  };
  useEffect(() => {
    let live = true;
    request('component.get', { ...target, facet })
      .then((r) => {
        if (live) {
          setResult(r);
          setError('');
          setSample(null);
          setQuery(String(r.properties?.domain_range?.[0] ?? ''));
        }
      })
      .catch((e) => {
        if (live) setError(String(e));
      });
    return () => {
      live = false;
    };
  }, [doc.id, doc.revision, facet, componentId, instanceId]);
  const p = result?.properties || result?.facets?.[facet] || {},
    source = p.source || {},
    editable = !doc.read_only && (doc.kind === 'schlib' || doc.kind === 'pcblib');
  async function importManifest() {
    try {
      const path = await openFile('选择器件清单 component.json');
      if (path) {
        await request('component.bind', { ...target, manifest_path: path });
        await refresh();
        notify('已导入器件清单与模型资源');
      }
    } catch (e) {
      notify(String(e));
    }
  }
  async function rebind() {
    try {
      const properties = JSON.parse(propsText),
        path = await openFile('选择模型资源文件');
      if (path) {
        await request('component.bind', { ...target, facet, path, properties });
        setBind(false);
        await refresh();
      }
    } catch (e) {
      notify(String(e));
    }
  }
  async function getSample() {
    try {
      const at = Number(query);
      if (!query.trim() || !Number.isFinite(at)) throw Error('请输入有效采样坐标');
      const r = await request('component.sample', { ...target, facet, at });
      if (r.error) throw Error([r.error.code, r.error.message].filter(Boolean).join(' · '));
      setSample(r.sample);
    } catch (e) {
      notify(String(e));
    }
  }
  return (
    <section className="pane-sheet component-view">
      <div className="sheet-header">
        <div>
          <div className="eyebrow">{uiText('器件模型')}</div>
          <h1>{result?.name || uiText('器件属性')}</h1>
          <code>
            {result?.id || doc.name}
            {result?.revision ? '  /  ' + result.revision : ''}
          </code>
        </div>
        {editable && (
          <button onClick={importManifest}>
            <Icon name="ui/file-input" />
            {uiText('导入器件清单')}
          </button>
        )}
      </div>
      <div className="facet-tabs">
        {facets.map(([k, title, icon]) => (
          <button key={k} className={k === facet ? 'chosen' : ''} onClick={() => setFacet(k)}>
            <Icon name={icon} />
            {uiText(title).replace('器件', '')}
          </button>
        ))}
      </div>
      {error ? (
        <div className="empty">
          <h3>{uiText('尚未加载器件资源')}</h3>
          <p>{error}</p>
          {editable && <button onClick={importManifest}>{uiText('选择器件清单')}</button>}
        </div>
      ) : !result ? (
        <div className="empty">{uiText('读取器件模型…')}</div>
      ) : (
        <>
          <div className="section-line">
            <h3>{uiText(facets.find((f) => f[0] === facet)?.[1] ?? '')}</h3>
            <span className="quiet">
              {result.facet_status?.[facet] || p.status || 'unbound'} {uiText('· 完整度')}{' '}
              {result.ready_count ?? 0} / 5
            </span>
            {editable && (
              <button
                onClick={() => {
                  const { source: _s, status: _t, ...metadata } = p;
                  setPropsText(JSON.stringify(metadata, null, 2));
                  setBind(true);
                }}
              >
                {uiText('绑定资源')}
              </button>
            )}
          </div>
          {(facet === 'symbol' || facet === 'land') && (
            <Geometry facet={facet} g={result.geometry} />
          )}
          {facet === 'body' && (
            <StepSolid step={result.step || ''} fallback={<Body step={result.step || ''} />} />
          )}
          {(facet === 'time' || facet === 'freq') && result.rows?.length > 0 && (
            <>
              <Chart rows={result.rows} p={p} />
              <form
                className="sample-bar"
                onSubmit={(e) => {
                  e.preventDefault();
                  getSample();
                }}
              >
                <label>
                  {p.axis?.quantity || '采样坐标'}{' '}
                  <input
                    type="number"
                    step="any"
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                  />{' '}
                  {p.axis?.unit}
                </label>
                <button type="submit">{uiText('查询采样')}</button>
                <button type="button" onClick={() => setShowData(!showData)}>
                  {showData ? uiText('收起') : uiText('查看')}
                  {uiText('数据表')}
                </button>
              </form>
              {sample && (
                <div className="sample-result">
                  <code>
                    {sample.actual} {sample.unit} · {sample.match}
                  </code>
                  {Object.entries(sample.values || {}).map(([k, v]) => (
                    <span key={k}>
                      {k}{' '}
                      <b>
                        {String(v)} {sample.units?.[k]}
                      </b>
                    </span>
                  ))}
                </div>
              )}
              {showData && (
                <div className="table-scroll">
                  <table>
                    <thead>
                      <tr>
                        {Object.keys(result.rows[0]).map((k) => (
                          <th key={k}>{k}</th>
                        ))}
                      </tr>
                    </thead>
                    <tbody>
                      {result.rows.map((r: Row, i: number) => (
                        <tr key={i}>
                          {Object.values(r).map((n, j) => (
                            <td key={j}>{n}</td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </>
          )}
          <h3 className="subheading">{uiText('资源与可追溯性')}</h3>
          {Object.entries({
            文件: source.path,
            格式: source.format,
            'SHA-256': source.sha256,
            来源: source.provenance,
            适用条件: p.applicability || p.quality,
            测试方法: p.test_setup,
            坐标系: p.frame,
          })
            .filter(([, v]) => v)
            .map(([k, v]) => (
              <DataRow key={k} name={k} value={String(v)} />
            ))}
          {p.conditions?.map((c: any) => (
            <DataRow key={c.quantity} name={c.quantity} value={String(c.value) + ' ' + c.unit} />
          ))}
          <details>
            <summary>{uiText('完整模型属性')}</summary>
            <pre>{JSON.stringify(p, null, 2)}</pre>
          </details>
          {result.diagnostics?.length > 0 && <Diagnostics items={result.diagnostics} />}
          {editable && p.source && (
            <button
              className="subtle danger"
              onClick={async () => {
                try {
                  await request('component.unbind', { ...target, facet });
                  await refresh();
                } catch (e) {
                  notify(String(e));
                }
              }}
            >
              {uiText('解除此项绑定')}
            </button>
          )}
        </>
      )}
      {bind && (
        <Dialog title={uiText('绑定模型资源')} close={() => setBind(false)}>
          <div className="dialog-body">
            <p>{uiText('指定模型属性，然后选择对应的资源文件。')}</p>
            <label>
              {uiText('属性 JSON')}
              <textarea
                rows={10}
                value={propsText}
                onChange={(e) => setPropsText(e.target.value)}
              />
            </label>
          </div>
          <footer>
            <button onClick={() => setBind(false)}>{uiText('取消')}</button>
            <button className="primary" onClick={rebind}>
              {uiText('选择资源文件')}
            </button>
          </footer>
        </Dialog>
      )}
    </section>
  );
}
