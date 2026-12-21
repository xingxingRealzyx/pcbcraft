import { copperKey, displayCopper, touchesCopper } from './stackup';
import { t } from './i18n';
import { useEffect, useRef, useState } from 'react';
import type { Neck, WidthSource } from './widthPolicy';
import { request } from './bridge';
import { atTrackPoint } from './routeGeometry';
import type { Diagnostic, Doc, Obj, Point, Tool } from './model';

export type RouteMode = 'direct' | 'walkaround' | 'shove';
export type RouteStyle = '45' | 'orthogonal';
export type RouteDimensions = { width?: number; via_diameter: number; via_drill: number };
export type ViaType = 'through' | 'blind' | 'buried' | 'micro';
export type RouteWaypoint = Point & { layer?: string; via_type?: ViaType };
export type RouteLaunch = { document_id: string; revision: number; seq: number; start: Point; layer: string; net: string };
export type RouteWidth = { width_source?: WidthSource; width_locked?: boolean; inherit_id?: string };
export type RouteRequest = RouteDimensions & RouteWidth & {
  start: Point;
  end: Point;
  layer: string;
  waypoints: RouteWaypoint[];
  style: RouteStyle;
  mode: RouteMode;
  net?: string;
};
export type RouteResult = RouteWidth & {
  necks?: Neck[];
  document_id: string;
  revision: number;
  routed: boolean;
  committed: boolean;
  net: string | null;
  points: Point[];
  segments: Obj[];
  moved_objects?: Obj[];
  diagnostics: (Diagnostic & {
    actual_nm?:number; required_nm?:number; full_width_gap_nm?:number; required_gap_nm?:number;
  })[];
};
export const routeModes: [RouteMode, string][] = [
  ['direct', '直接'], ['walkaround', '绕障'], ['shove', '推挤'],
];
export const copperLayer = copperKey;
export const onCopperLayer = touchesCopper;
export function routeTerminalAt(doc: Doc, point: Point, layer: string) {
  return doc.data.objects.some((o) =>
    ['pad', 'via', 'track'].includes(o.type) && onCopperLayer(o, layer) &&
    ((o.x === point.x && o.y === point.y) ||
      (o.type === 'track' && atTrackPoint(o, point))),
  );
}

type Draft = { start: Point; layer: string; waypoints: RouteWaypoint[]; revision: number; net?: string };
export function useRouteDraft({ doc, tool, layer, style, mode, dimensions, cursor, onCommit, onLayer, notify }: {
  doc: Doc;
  tool: Tool;
  layer: string;
  style: RouteStyle;
  mode: RouteMode;
  dimensions: RouteDimensions & RouteWidth & { via_type?: ViaType };
  cursor: Point | null;
  onCommit: (route: RouteRequest) => Promise<boolean>;
  onLayer: (layer: string) => void;
  notify: (message: string) => void;
}) {
  const [draft, setDraft] = useState<Draft | null>(null);
  const [preview, setPreview] = useState<RouteResult | null>(null);
  const busy = useRef(false);
  // Bound expensive previews to one in flight. A slow route or a cancelled
  // gesture must never push the latest pointer position behind stale jobs.
  const waiting = useRef<(() => Promise<void>) | null>(null);
  const solving = useRef(false);
  async function dispatch(task:()=>Promise<void>) {
    waiting.current=task;
    if(solving.current)return;
    solving.current=true;
    try {
      while(waiting.current) {
        const next:()=>Promise<void>=waiting.current;
        waiting.current=null;
        await next();
      }
    } finally {solving.current=false}
  }
  const currentLayer = draft?.waypoints.reduce((l, p) => p.layer || l, draft.layer) || layer;
  const lastPoint = draft?.waypoints.at(-1) || draft?.start;
  const same = (a: Point, b: Point) => a.x === b.x && a.y === b.y;
  const live = draft && draft.revision === doc.revision && tool === 'track' ? draft : null;
  function cancel() { setDraft(null); setPreview(null); }
  function params(end: Point): RouteRequest | null {
    if (!live) return null;
    const waypoints = [...live.waypoints];
    if (waypoints.length && !waypoints.at(-1)!.layer && same(waypoints.at(-1)!, end)) waypoints.pop();
    return { start: live.start, end, layer: live.layer, waypoints, style, mode, ...dimensions, ...(live.net && { net: live.net }) };
  }
  useEffect(() => { cancel(); }, [doc.id, doc.revision, tool]);
  // Sidebar layer changes during a draft are a real transition, never a silent
  // reassignment of copper already placed on the starting layer.
  useEffect(() => {
    if (live && layer !== currentLayer && cursor) changeLayer(layer, cursor);
  }, [layer]);
  useEffect(() => {
    setPreview(null);
    const route = cursor && params(cursor);
    if (!route || (same(route.start, route.end) && !route.waypoints.length)) return;
    let current = true;
    const timer = setTimeout(() => dispatch(async () => {
      await request<RouteResult>('board.route', {
        ...route, document_id: doc.id, expected_revision: doc.revision, preview: true,
      }).then((result) => {
        if (current && result.document_id===doc.id && result.revision===doc.revision) setPreview(result);
      }).catch((error) => {
        if (current) setPreview({ document_id: doc.id, revision: doc.revision,
          routed: false, committed: false, net: null, points: [], segments: [],
          diagnostics: [{ code: 'ROUTE_ERROR', message: String(error) }] });
      });
    }), 65);
    return () => { current = false; waiting.current=null; clearTimeout(timer); };
  }, [doc.id, doc.revision, draft, cursor, style, mode, dimensions.width, dimensions.width_source, dimensions.width_locked, dimensions.inherit_id, dimensions.via_diameter, dimensions.via_drill, dimensions.via_type]);

  async function finish(point: Point | null = cursor) {
    if (!point || busy.current) return;
    const route = params(point);
    if (!route) return;
    busy.current = true;
    try { if (await onCommit(route)) cancel(); }
    finally { busy.current = false; }
  }
  function click(point: Point, terminal: boolean) {
    if (busy.current) return;
    if (!live) {
      const nets = new Set(doc.data.objects.filter(o => o.net && onCopperLayer(o, layer) &&
        (['track','pad','via'].includes(o.type) && same(o,point) ||
          o.type==='track' && atTrackPoint(o, point))).map(o=>o.net));
      const net = nets.size===1 ? [...nets][0] : undefined;
      setDraft({ start: point, layer, waypoints: [], revision: doc.revision, net });
      notify(t('点击拐点，V 换层，连接焊盘或走线，或按 Enter 完成，Esc 取消','Click for a bend. V changes layers. Connect a pad or track, or press Enter to finish. Esc cancels.'));
    } else if (terminal && !same(live.start, point)) {
      void finish(point);
    } else if (lastPoint && !same(lastPoint, point)) {
      setDraft({ ...live, waypoints: [...live.waypoints, point] });
    }
  }
  function begin(point: Point, startingLayer: string, net?: string) {
    setDraft({ start: point, layer: startingLayer, waypoints: [], revision: doc.revision, net });
    onLayer(startingLayer);
  }
  function changeLayer(next: string, point: Point | null = cursor) {
    if (!live || !point || next === currentLayer || busy.current) return;
    if (copperKey(next) === copperKey(currentLayer)) return;
    const names = displayCopper(doc.data).map(copperKey);
    if (!names.includes(copperKey(next)) || !names.includes(copperKey(currentLayer))) {
      notify(t('请选择叠层中已启用的铜层','Select a copper layer in this stack.'));
      onLayer(currentLayer);
      return;
    }
    const waypoints = [...live.waypoints];
    const via = dimensions.via_type ? {via_type: dimensions.via_type} : {};
    // Two changes at the same point cancel the uncommitted via.
    if (waypoints.length && same(waypoints.at(-1)!, point)) {
      const before = waypoints.slice(0, -1).reduce((l, p) => p.layer || l, live.layer);
      waypoints[waypoints.length - 1] = { x: point.x, y: point.y, ...(copperKey(next) !== copperKey(before) && { layer: next, ...via }) };
    } else waypoints.push({ ...point, layer: next, ...via });
    setDraft({ ...live, waypoints });
    onLayer(next);
    notify(t('已预览换层过孔，继续布线；Enter 完成，Esc 取消','Via preview active. Keep routing or press Enter to finish. Esc cancels.'));
  }
  function switchLayer(point: Point | null = cursor) {
    const names = displayCopper(doc.data);
    if (names.length < 2) return notify(t('单层板无法换层','This board has only one copper layer.'));
    changeLayer(names[(names.map(copperKey).indexOf(copperKey(currentLayer)) + 1) % names.length], point);
  }
  function back() {
    if (!live || busy.current) return;
    if (!live.waypoints.length) { cancel(); return; }
    const waypoints = live.waypoints.slice(0, -1);
    const next = waypoints.reduce((l, p) => p.layer || l, live.layer);
    setDraft({ ...live, waypoints });
    onLayer(next);
  }
  return { draft: live, preview, currentLayer, busy: busy.current, begin, click, finish, cancel, switchLayer, back };
}
