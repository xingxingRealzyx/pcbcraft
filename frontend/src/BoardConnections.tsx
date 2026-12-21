import { t as uiText } from './i18n';
import { useEffect, useState } from 'react';
import { request } from './bridge';
import { Dialog } from './shared';
import { mm, objectName, type Doc, type Point } from './model';

export type Airwire = {
  id: string;
  net: string;
  from: Point & { object_id: string; layer?: string };
  to: Point & { object_id: string; layer?: string };
  object_ids: string[];
  locations_nm: [number, number][];
  layers: string[];
};
export type ConnectivityReport = {
  document_id: string;
  revision: number;
  unconnected_count: number;
  nets: { name: string; component_count: number; unconnected_count: number }[];
  airwires: Airwire[];
  complete?: boolean;
  limitations?: string[];
};
export function useBoardConnectivity(doc?: Doc) {
  const [report, setReport] = useState<ConnectivityReport | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    setReport(null);
    setError('');
    if (doc?.kind !== 'pcb') return;
    let current = true;
    const timer = setTimeout(() => {
      request<ConnectivityReport>('board.connectivity', {
        document_id: doc.id,
        expected_revision: doc.revision,
      })
        .then((value) => {
          if (current) setReport(value);
        })
        .catch((reason) => {
          if (current) setError(String(reason));
        });
    }, 100);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [doc?.id, doc?.revision]);
  return {
    report: report?.document_id === doc?.id && report?.revision === doc?.revision ? report : null,
    error,
  };
}

export function BoardConnections({
  doc,
  report,
  error,
  close,
  locate,
  route,
}: {
  doc: Doc;
  report: ConnectivityReport | null;
  error: string;
  close: () => void;
  locate: (wire: Airwire, report: ConnectivityReport) => void;
  route: (wire: Airwire, report: ConnectivityReport) => void;
}) {
  const [filter, setFilter] = useState('');
  const wires =
    report?.airwires.filter((w) => w.net.toLowerCase().includes(filter.toLowerCase())) || [];
  const stale = !report || report.document_id !== doc.id || report.revision !== doc.revision;
  function endpoint(point: Airwire['from']) {
    const object = doc.data.objects.find((o) => o.id === point.object_id);
    const parent = object && doc.data.objects.find((o) => o.id === object.parent);
    return object?.type === 'pad'
      ? `${parent ? objectName(parent) + ' / ' : ''}${uiText('焊盘', 'Pad')} ${object.number || objectName(object)}`
      : `${object ? objectName(object) : uiText('铜区')} (${mm(point.x)}, ${mm(point.y)})`;
  }
  return (
    <Dialog title={uiText('未连接网络')} close={close} wide>
      <div className="dialog-body connections">
        <input
          aria-label={uiText('筛选网络')}
          placeholder={uiText('按网络名筛选')}
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
        />
        <p role="status">
          {error ||
            (report
              ? `${report.unconnected_count}${uiText(' 条待连接 · ', ' airwires · ')}${report.nets.filter((n) => n.unconnected_count).length}${uiText(' 个网络', ' nets')}`
              : uiText('正在计算连通性…'))}
        </p>
        {report?.limitations?.map((text, i) => (
          <p className="connection-note" key={i}>
            {text}
          </p>
        ))}
        {report && !report.airwires.length && (
          <p>
            {report.complete === false
              ? uiText('当前几何未发现待连接，请结合 KiCad DRC 复核。')
              : uiText('所有已命名网络均已连接。')}
          </p>
        )}
        <ul className="connection-list">
          {wires.map((wire) => (
            <li key={wire.id}>
              <div>
                <b>{wire.net}</b>
                <small>
                  {endpoint(wire.from)} → {endpoint(wire.to)}
                </small>
              </div>
              <button disabled={stale} onClick={() => locate(wire, report!)}>
                {uiText('定位')}
              </button>
              <button disabled={stale || doc.read_only} onClick={() => route(wire, report!)}>
                {uiText('开始布线')}
              </button>
            </li>
          ))}
        </ul>
      </div>
    </Dialog>
  );
}
