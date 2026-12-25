import type { ViaType } from './routing';
import { copperKey, copperNames } from './stackup';
import { LocalReroute, replaceable, type Replacement } from './LocalReroute';
import { lengthText, unitName, parseLength } from './preferences';
import { failureText, routeText, routeLength, connectedTracks, RouteInspector, sourceName, sources, useResolvedWidth } from './RouteInspector';
import { type WidthSource } from './widthPolicy';
import { CandidatePicker, defaultPick, eligible, inFrame, PickPanel } from './EditorSelection';
import { t } from './i18n';
import { Icon } from './shared';
import { useCopperRenderer, type GraphicsMode } from './CopperRenderer';
import { boardNetPicker, brightenCopper } from './boardHover';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { snapNm } from './geometry';
import { boardPadPolygon, tracePadPolygon } from './padPolygon';
import type { DiagnosticFocus } from './diagnosticFocus';
import type { Airwire } from './BoardConnections';
import { useDragPreview, type DragResult, type TrackDrag } from './trackDrag';
import { closestTrackPoint } from './routeGeometry';
import { copperLayer, onCopperLayer, routeTerminalAt, routeModes, useRouteDraft, type RouteMode, type RouteDimensions, type RouteLaunch, type RouteRequest } from './routing';
import {
  MM,
  boardLayers,
  canMoveBoardObject,
  labels,
  lines,
  makeObject,
  moveObject,
  rectangles,
  type Doc,
  type Obj,
  type Point,
  type Tool,
} from './model';

type View = { cx: number; cy: number; scale: number };
type Props = {
  doc: Doc;
  grid: number;
  graphicsMode: GraphicsMode;
  onGraphicsMode: (mode: GraphicsMode) => void;
  boardViewport?: { current: () => View | undefined; save: (v: View) => void };
  mirrored: boolean;
  tool: Tool;
  layer: string;
  routeStyle: '45' | 'orthogonal';
  routeMode: RouteMode;
  dragMode: 'direct' | 'shove';
  onDragMode: (mode: 'direct' | 'shove') => void;
  onTrackDrag: (gesture: TrackDrag, preview: DragResult) => Promise<void>;
  onRouteMode: (mode: RouteMode) => void;
  onRouteStyle: (style: '45' | 'orthogonal') => void;
  onRoute: (route: RouteRequest) => Promise<boolean>;
  onRouteLayer: (layer: string) => void;
  routeLaunch: RouteLaunch | null;
  widthKey?: string;
  refresh:()=>Promise<unknown>;
  onOpenRules?: () => void;
  onWidthReview?: () => void;
  onRouteTool?: () => void;
  airwires: Airwire[];
  unconnectedCount?: number;
  onConnections: () => void;
  hidden: Set<string>;
  selection: string[];
  diagnosticFocus: DiagnosticFocus | null;
  fitKey: number;
  zoomKey: { seq: number; delta: number };
  onSelect: (ids: string[]) => void;
  onPlace: (o: Partial<Obj>) => Promise<boolean>;
  onMove: (ids: string[], dx: number, dy: number) => Promise<unknown>;
  onEdit: (id: string, changes: Partial<Obj>) => Promise<unknown>;
  onPosition: (p: Point) => void;
  onNotice: (s: string) => void;
  onContext: (e: { x: number; y: number }) => void;
};
const nmToMm = (n: number | undefined) => (n || 0) / MM;
const bound = (v: number, min: number, max: number) => Math.max(min, Math.min(max, v));
function objectIsHidden(o: Obj, hidden: Set<string>, doc: Doc) {
  if (!hidden.size) return false;
  if (o.type === 'via' || o.layers?.includes('*.Cu') || o.layers?.includes('F&B.Cu') ||
    (o.type === 'pad' && !o.layers?.length && (o.plated || (o.drill || 0) > 0)))
    return !copperNames(doc.data).some(name => !hidden.has(name) && onCopperLayer(o,name));
  return o.layers?.length ? o.layers.every((name) => hidden.has(name)) : hidden.has(o.layer || '');
}
function objectBounds(o: Obj) {
  if (o.bounds_nm) return o.bounds_nm;
  if (lines.has(o.type) && o.x2 !== undefined && o.y2 !== undefined)
    return [Math.min(o.x, o.x2), Math.min(o.y, o.y2), Math.max(o.x, o.x2), Math.max(o.y, o.y2)];
  const w = o.w || o.diameter || 0.8 * MM,
    h = o.h || o.diameter || 0.8 * MM;
  const angle = ((o.rotation || 0) * Math.PI) / 180;
  const dx = (Math.abs(w * Math.cos(angle)) + Math.abs(h * Math.sin(angle))) / 2;
  const dy = (Math.abs(w * Math.sin(angle)) + Math.abs(h * Math.cos(angle))) / 2;
  return [o.x - dx, o.y - dy, o.x + dx, o.y + dy];
}
function fit(doc: Doc, width: number, height: number, hidden: Set<string>): View {
  let xmin = Infinity,
    ymin = Infinity,
    xmax = -Infinity,
    ymax = -Infinity;
  const extend = (x: number, y: number) => {
    if (Number.isFinite(x) && Number.isFinite(y)) {
      xmin = Math.min(xmin, x);
      xmax = Math.max(xmax, x);
      ymin = Math.min(ymin, y);
      ymax = Math.max(ymax, y);
    }
  };
  const board = doc.data.board_bounds_nm;
  if (board) {
    extend(board[0], board[1]);
    extend(board[2], board[3]);
  } else
    for (const item of doc.data.drawing || []) {
      if (hidden.has(item.layer) || item.drill_layers?.every(l => hidden.has(l))) continue;
      if (item.pts) for (const [x, y] of item.pts) extend(x, y);
      if (item.x !== undefined && item.y !== undefined) {
        const r = item.r || 0;
        extend(item.x - r, item.y - r);
        extend(item.x + r, item.y + r);
      }
    }
  if (!board && !doc.data.drawing?.length)
    for (const o of doc.data.objects) {
      if (objectIsHidden(o, hidden, doc)) continue;
      const bb = objectBounds(o);
      extend(bb[0], bb[1]);
      extend(bb[2], bb[3]);
    }
  if (xmin === Infinity)
    return { cx: 0, cy: 0, scale: doc.kind === 'pcblib' || doc.kind === 'schlib' ? 20 : 12 };
  return {
    cx: (xmin + xmax) / 2,
    cy: (ymin + ymax) / 2,
    scale: bound(
      Math.min(
        (width - 70) / Math.max(3, (xmax - xmin) / MM),
        (height - 67) / Math.max(3, (ymax - ymin) / MM),
      ),
      0.06,
      70,
    ),
  };
}
function routeAnchor(
  doc: Doc,
  point: Point,
  gridPoint: Point,
  scale: number,
  hidden: Set<string>,
  layer: string,
): Point {
  let choice = gridPoint,
    best = Infinity;
  const tolerance = (7 * MM) / scale;
  for (const o of doc.data.objects) {
    if (objectIsHidden(o, hidden, doc) || !onCopperLayer(o, layer)) continue;
    if (o.type === 'pad' || o.type === 'via') {
      const bb = objectBounds(o);
      if (
        point.x < bb[0] - tolerance ||
        point.x > bb[2] + tolerance ||
        point.y < bb[1] - tolerance ||
        point.y > bb[3] + tolerance
      )
        continue;
      if (o.shape === 'polygon' && distanceToContour(point, boardPadPolygon(o)) > tolerance) continue;
      const distance = Math.hypot(o.x - point.x, o.y - point.y);
      if (distance < best) {
        choice = { x: o.x, y: o.y };
        best = distance;
      }
    } else if (o.type === 'track') {
      const anchor = closestTrackPoint(o, point);
      if (anchor && anchor.distance <= tolerance && anchor.distance < best) {
        choice = anchor.point;
        best = anchor.distance;
      }
    }
  }
  return choice;
}
function distanceToSegment(p: Point, ax: number, ay: number, bx: number, by: number) {
  const dx = bx - ax,
    dy = by - ay;
  const t = bound(((p.x - ax) * dx + (p.y - ay) * dy) / (dx * dx + dy * dy || 1), 0, 1);
  return Math.hypot(p.x - ax - t * dx, p.y - ay - t * dy);
}
function distanceToContour(p: Point, pts: number[][]) {
  let inside = false,
    distance = Infinity;
  for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
    const [ax, ay] = pts[j],
      [bx, by] = pts[i];
    if (ay > p.y !== by > p.y && p.x < ax + ((bx - ax) * (p.y - ay)) / (by - ay)) inside = !inside;
    distance = Math.min(distance, distanceToSegment(p, ax, ay, bx, by));
  }
  return inside ? 0 : distance;
}
type TrackHandle = 'start' | 'mid' | 'end';
const handleKeys = { start: ['x', 'y'], mid: ['mid_x', 'mid_y'], end: ['x2', 'y2'] } as const;
const handles: TrackHandle[] = ['start', 'mid', 'end'];
function handlePoint(o: Obj, handle: TrackHandle): Point | null {
  const [kx, ky] = handleKeys[handle];
  const x = o[kx],
    y = o[ky];
  return x !== undefined && y !== undefined ? { x, y } : null;
}
function hitTest(doc: Doc, point: Point, scale: number, hidden: Set<string>, tool: Tool, filter=defaultPick, hits?: Obj[]) {
  let best: Obj | undefined,
    score = Infinity;
  const tol = (6 / scale) * MM;
  for (const o of doc.data.objects) {
    if (objectIsHidden(o, hidden, doc)) continue;
    if (!eligible(o,filter)) continue;
    if (tool === 'edit_track' && o.type !== 'track') continue;
    if (tool === 'move_footprint' && o.type !== 'footprint' && o.type !== 'pad') continue;
    let dist: number;
    if (Array.isArray(o.points) && o.points.length) {
      const vertices = o.points as number[][];
      dist = Math.min(...vertices.map(([x,y],i) => {
        const [u,v] = vertices[(i + 1) % vertices.length];
        return distanceToSegment(point, x, y, u, v);
      }));
    } else if (o.type === 'pad' && o.shape === 'polygon') {
      dist = distanceToContour(point, boardPadPolygon(o));
    } else if (o.contours?.length) {
      dist = Math.min(...o.contours.map((pts) => distanceToContour(point, pts)));
    } else if (o.pts?.length) {
      dist = Infinity;
      for (let i = 1; i < o.pts.length; i++) {
        const [ax, ay] = o.pts[i - 1],
          [bx, by] = o.pts[i];
        dist = Math.min(dist, distanceToSegment(point, ax, ay, bx, by));
      }
      dist = Math.max(0, dist - (o.width || 0) / 2);
    } else if (lines.has(o.type) && o.x2 !== undefined && o.y2 !== undefined) {
      dist = Math.max(0, distanceToSegment(point, o.x, o.y, o.x2, o.y2) - Number(o.width || 0) / 2);
    } else if (o.type === 'via') {
      dist = Math.max(0, Math.hypot(point.x - o.x, point.y - o.y) - (o.diameter || 0) / 2);
    } else {
      const b = objectBounds(o);
      const dx = Math.max(b[0] - point.x, 0, point.x - b[2]),
        dy = Math.max(b[1] - point.y, 0, point.y - b[3]);
      dist = Math.hypot(dx, dy);
      if (o.type === 'outline' && dist === 0)
        dist = Math.min(point.x - b[0], b[2] - point.x, point.y - b[1], b[3] - point.y);
    }
    // Within a footprint prefer its land or the routed copper under the pointer.
    const priority =
      o.type === 'footprint' && o.bounds_nm
        ? tol * 1.1
        : o.type === 'outline'
          ? 0.002
          : o.type === 'track'
            ? 0.001
            : 0;
    if (dist <= tol) hits?.push(o);
    if (dist <= tol && dist + priority <= score) {
      best = o;
      score = dist + priority;
    }
  }
  if (tool === 'move_footprint' && best?.type === 'pad') {
    return doc.data.objects.find((o) => o.id === best.parent);
  }
  return best;
}
const symbolPaths:Record<string,string> = {
  resistor:'M-2.54 0H-2V-.75H2V.75H-2V0M2 0H2.54',
  capacitor:'M-2.54 0H-.38M-.38 -1.25V1.25M.38 -1.25V1.25M.38 0H2.54',
  diode:'M-2.54 0H-1M-1 -1.1V1.1M-1 0L1 -1.1V1.1ZM1 0H2.54',
  led:'M-2.54 0H-1M-1 -1.1V1.1M-1 0L1 -1.1V1.1ZM1 0H2.54M-.6 -1.1l-1 -1m.6 0h-.6v.6M.5 -1.5l-1 -1m.6 0h-.6v.6',
  crystal:'M-2.54 0H-1M-1 -1V1M1 -1V1M1 0H2.54M-.55 -1.4H.55V1.4H-.55Z',
  switch:'M-2.54 0H-1.5L1.3 -1.3M1.5 0H2.54',
};

export default function EditorCanvas(props: Props) {
  const { doc, grid, tool, layer, selection, hidden, fitKey, zoomKey, mirrored, boardViewport } = props;
  const focus =
    props.diagnosticFocus?.document_id === doc.id && props.diagnosticFocus.revision === doc.revision
      ? props.diagnosticFocus
      : null;
  const xDirection = mirrored ? -1 : 1;
  const selecting = tool === 'select' || tool === 'move_footprint' || tool === 'edit_track';
  const placing = useRef(false);
  const box = useRef<HTMLDivElement>(null),
    canvas = useRef<HTMLCanvasElement>(null);
  const backend = useRef<HTMLSpanElement>(null);
  const dense = useMemo(() => (doc.data.drawing?.length ?? 0) > 128
    || doc.data.objects.length > 128
    || doc.data.objects.some(o => o.type === 'zone' && Array.isArray(o.filled_polygons) && o.filled_polygons.length > 128),
    [doc.data]);
  const graphics = useCopperRenderer(props.graphicsMode,
    doc.kind === 'pcb' && (dense || props.graphicsMode === 'webgl2'));
  const [shoveVias, setShoveVias] = useState(true);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const [view, setView] = useState<View>(
    () => boardViewport?.current() ?? { cx: 0, cy: 0, scale: 12 },
  );
  const camera = useRef(view);
  const changeView = useCallback(
    (next: View, remember: boolean) => {
      camera.current = next;
      setView(next);
      if (remember) boardViewport?.save(next);
    },
    [boardViewport],
  );
  const [cursor, setCursor] = useState<Point | null>(null),
    [start, setStart] = useState<Point | null>(null);
  const [source,setSource]=useState<WidthSource>(doc.data.imported_kicad?'manual':'rule');
  const widthKey=(props.widthKey||'W').toUpperCase();
  const unit=unitName();
  const [widthInput,setWidthInput]=useState(()=>({unit,text:routeText(Math.max(250000,doc.data.rules?.min_track_width||0))}));
  const manual=widthInput.unit===unit?widthInput.text:routeText(parseLength(widthInput.text,widthInput.unit)??undefined);
  const setManual=(text:string)=>setWidthInput({unit,text});
  const [lockedTarget,lockWidth]=useState<number>();
  const widthLocked=lockedTarget!=null;
  const [inheritId,setInheritId]=useState('');
  const [expanded,setExpanded]=useState(false);
  const [filter,setFilter]=useState(defaultPick);
  const [showFilter,setShowFilter]=useState(false);
  const [contrast,setContrast]=useState(false);
  const [partial,setPartial]=useState(!!doc.data.imported_kicad);
  const [overlap,setOverlap]=useState<{x:number;y:number;objects:Obj[]}|null>(null);
  const [marquee,setMarquee]=useState<{a:Point;b:Point}|null>(null);
  const [blocked,setBlocked]=useState<{input:TrackDrag;result:DragResult}|null>(null);
  const [reroute,setReroute]=useState<Replacement>();
  const [anchor,setAnchor]=useState<{point:Point;layer:string}>();
  const pickedTrack=useMemo(()=>doc.data.objects.find(o=>o.type==='track'&&selection.length===1&&o.id===selection[0]),[doc.data,selection]);
  const connected=useMemo(()=>anchor ? connectedTracks(doc,anchor.point,anchor.layer) : pickedTrack ? [pickedTrack] : [],[doc.data,anchor,pickedTrack]);
  const inherited=connected.find(o=>o.id===(inheritId||pickedTrack?.id)) ??
    (connected.length&&connected.every(o=>o.width===connected[0].width)?connected[0]:undefined);
  const original=inherited?.width;
  const manualNm=routeLength(manual);
  const [viaType, setViaType] = useState<ViaType>('through');
  const [routeDimensions, setRouteDimensions] = useState<Required<RouteDimensions>>(() => {
    const rules = doc.data.rules || {};
    const drill = Math.max(300000, rules.min_drill || 0);
    return { width: Math.max(250000, rules.min_track_width || 0),
      via_drill: drill, via_diameter: Math.max(600000, rules.min_via_diameter || 0, drill + 2 * (rules.min_annular_ring || 150000)) };
  });
  const routing = useRouteDraft({ doc, tool, layer, style: props.routeStyle, mode: props.routeMode,
    dimensions: {
      ...(copperNames(doc.data).length > 2 && {via_type:viaType}),
      via_diameter: routeDimensions.via_diameter, via_drill: routeDimensions.via_drill,
      ...((source==='manual'||widthLocked)&&{width:lockedTarget??manualNm??0}),
      ...(!doc.data.imported_kicad&&{width_source:source,width_locked:widthLocked}),
      ...(source==='inherit'&&inherited&&anchor&&{inherit_id:inherited.id}),
    },
    cursor, onCommit: props.onRoute,
    onLayer: props.onRouteLayer, notify: props.onNotice });
  const routePreview = routing.preview;
  const liveWidth = routePreview?.segments?.filter(o => o.type === 'track').at(-1)?.width;
  const widthNet=routing.draft?.net || routePreview?.net || inherited?.net || (!routing.draft?pickedTrack?.net:undefined);
  const resolved=useResolvedWidth(doc,tool==='track'?widthNet:undefined,routing.currentLayer);
  const manualValue=lockedTarget??(source==='manual'?manualNm:source==='inherit'?original:resolved.preferred);
  const choose=(value:WidthSource)=>{
    if (widthLocked||doc.data.imported_kicad) return;
    setSource(value);
    if (value==='manual'&&manualValue&&source!=='manual') setManual(routeText(manualValue));
  };
  const toggleLock=()=>{
    if (widthLocked) {lockWidth(undefined);return}
    if (!manualValue||manualValue<resolved.min||(resolved.max&&manualValue>resolved.max)) {
      props.onNotice(t('请选择合规的目标线宽','Select a valid target width'));return
    }
    if(source==='manual')setManual(routeText(manualValue));
    lockWidth(manualValue);
  };
  useEffect(()=>{
    if (!routing.draft) {setAnchor(undefined);setInheritId('');lockWidth(undefined)}
  },[routing.draft,doc.id,doc.revision]);
  useEffect(()=>{
    setBlocked(null);setOverlap(null);setMarquee(null);
    if(!selecting)setShowFilter(false);
    if(tool!=='track')setExpanded(false);
    lockWidth(undefined);
  },[tool,doc.id,doc.revision]);
  useEffect(()=>{
    if(doc.kind!=='pcb')return;
    const expand=()=>{setExpanded(true);setShowFilter(false);canvas.current?.focus()};
    const filters=()=>{setShowFilter(v=>!v);setExpanded(false)};
    const key=(e:KeyboardEvent)=>{
      if(e.defaultPrevented||e.isComposing||e.altKey||e.metaKey||e.ctrlKey||
        (e.target as HTMLElement).closest('dialog,input,textarea,select,[contenteditable]')||document.querySelector('dialog[open],.menu-wrap .dropdown,.context-menu'))return;
      if (e.shiftKey&&e.key==='F10'){
        const rect=canvas.current?.getBoundingClientRect();
        if(rect) {e.preventDefault();props.onContext({x:rect.left+rect.width/2,y:rect.top+rect.height/2})}
      }
      if (e.key==='Escape'&&(expanded||showFilter||overlap||blocked)) {
        e.preventDefault();e.stopPropagation();
        setExpanded(false);setShowFilter(false);setOverlap(null);setBlocked(null);canvas.current?.focus();return;
      }
      if (e.shiftKey&&e.key.toLowerCase()==='h'){e.preventDefault();setContrast(v=>!v)}
      if (tool!=='track'||e.shiftKey||doc.read_only) return;
      if (/^[1-4]$/.test(e.key)) {e.preventDefault();choose(sources[Number(e.key)-1]);setExpanded(true)}
      if(e.key.toLowerCase()==='l'&&!e.repeat) {e.preventDefault();toggleLock()}
    };
    window.addEventListener('pcbcraft:width',expand);
    window.addEventListener('pcbcraft:filter',filters);
    window.addEventListener('keydown',key,true);
    return ()=>{
      window.removeEventListener('pcbcraft:width',expand);
      window.removeEventListener('pcbcraft:filter',filters);
      window.removeEventListener('keydown',key,true);
    }
  });
  const lastLaunch = useRef(0);
  useEffect(() => {
    const launch = props.routeLaunch;
    if (!launch || launch.seq === lastLaunch.current || launch.document_id !== doc.id || launch.revision !== doc.revision || tool !== 'track') return;
    lastLaunch.current = launch.seq;
    routing.begin(launch.start, launch.layer, launch.net);
    setAnchor({point:launch.start,layer:launch.layer});
    setCursor(launch.start);
    canvas.current?.focus();
  }, [props.routeLaunch, doc.id, doc.revision, tool]);
  const [dragDelta, setDragDelta] = useState<Point | null>(null),
    [measurement, setMeasurement] = useState<[Point, Point] | null>(null);
  const pointer = useRef<{
    p: Point;
    screen: Point;
    view: View;
    pan: boolean;
    moveIds: string[];
    shove?: Omit<TrackDrag, 'dx' | 'dy'>;
    handle?: { object: Obj; kind: TrackHandle };
    committingAtRevision?: number;
    awaitingPreview?: boolean;
    frame?: { additive:boolean; prior:string[] };
  } | null>(null);
  const shove = pointer.current?.shove;
  const dragRequest = useMemo<TrackDrag | null>(() => {
    if (!shove || shove.expected_revision !== doc.revision || !dragDelta || (!dragDelta.x && !dragDelta.y)) return null;
    return { ...shove, dx: dragDelta.x, dy: dragDelta.y };
  }, [shove, dragDelta?.x, dragDelta?.y, doc.revision]);
  const dragReply = useDragPreview(dragRequest, partial);
  const dragPreview = dragReply?.result;
  const dragCaption = !dragRequest ? null
    : dragReply?.input !== dragRequest ? t('正在计算推挤… · Esc 取消','Calculating shove… · Esc cancels')
    : !dragReply.result.routed ? t('调整拖动位置 · Esc 取消','Adjust position · Esc cancels')
    : pointer.current?.committingAtRevision === undefined ? t('松开鼠标完成推挤 · Esc 取消','Release to apply shove · Esc cancels')
    : t('正在应用推挤…','Applying shove…');
  // A release can arrive before Rust has solved the last pointer position.
  // Only commit a matching preview, including any stop at fixed copper.
  useEffect(() => {
    const drag = pointer.current;
    if (!drag?.awaitingPreview) return;
    if (!dragRequest) {
      pointer.current = null;
      setDragDelta(null);
      return;
    }
    if (dragReply?.input !== dragRequest) return;
    drag.awaitingPreview = false;
    if(!dragReply.result.routed)setBlocked(dragReply);
    void props.onTrackDrag(dragRequest, dragReply.result).finally(() => {
      if (pointer.current === drag) {
        pointer.current = null;
        setDragDelta(null);
      }
    });
  }, [dragDelta, dragReply, dragRequest, props.onTrackDrag]);
  const [hoverNet, setHoverNet] = useState('');
  const hoverScreen = useRef<Point | null>(null);
  const netAt = useMemo(() => boardNetPicker(doc), [doc.data, doc.kind]);
  const copperColors = useMemo(() => {
    const colors = new Map<string, string>();
    for (const l of boardLayers(doc)) {
      if (typeof l === 'object' && l.color && /^#[\da-f]{6}$/i.test(l.color))
        colors.set(copperKey(l.name), l.color);
    }
    return colors;
  }, [doc.data, doc.kind]);
  function clearHover() {
    hoverScreen.current = null;
    setHoverNet('');
  }
  useEffect(() => {
    const pos = hoverScreen.current;
    setHoverNet(pos && !pointer.current ? netAt(world(pos.x, pos.y), hidden, layer) : '');
  }, [netAt, hidden, layer, size, view, mirrored]);
  const dark = doc.kind === 'pcb' || doc.kind === 'pcblib';
  useLayoutEffect(() => {
    const el = box.current!;
    const measure = () => {
      const w = el.clientWidth;
      const h = el.clientHeight;
      setSize((previous) => (previous.w === w && previous.h === h ? previous : { w, h }));
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const lastFit = useRef<{ doc: string; seq: number } | null>(null);
  useLayoutEffect(() => {
    const key = doc.id + '/' + String(doc.data.asset_id || '');
    const initial = key !== lastFit.current?.doc;
    if (!initial && fitKey === lastFit.current?.seq) return;
    const el = box.current;
    if (!el || !el.clientWidth || !el.clientHeight) return;
    const saved = initial ? boardViewport?.current() : undefined;
    changeView(saved ?? fit(doc, el.clientWidth, el.clientHeight, hidden), !saved);
    lastFit.current = { doc: key, seq: fitKey };
    setStart(null);
    setMeasurement(null);
  }, [doc, hidden, fitKey, boardViewport, changeView, size]);

  const lastZoom = useRef(zoomKey.seq);
  useLayoutEffect(() => {
    if (lastZoom.current === zoomKey.seq) return;
    lastZoom.current = zoomKey.seq;
    const v = camera.current;
    changeView({ ...v, scale: bound(v.scale * zoomKey.delta, 0.03, 800) }, true);
  }, [zoomKey, changeView]);
  const lastFocus = useRef<number | null>(null);
  useLayoutEffect(() => {
    if (!focus || focus.seq === lastFocus.current || !size.w || !size.h) return;
    const [x0, y0, x1, y1] = focus.bounds;
    changeView(
      focus.restore ?? {
        cx: x0 + (x1 - x0) / 2,
        cy: y0 + (y1 - y0) / 2,
        scale: bound(
          Math.min(
            Math.max(1, size.w - 100) / Math.max(4, (x1 - x0) / MM + 2),
            Math.max(1, size.h - 100) / Math.max(4, (y1 - y0) / MM + 2),
          ),
          0.03,
          100,
        ),
      },
      true,
    );
    lastFocus.current = focus.seq;
    pointer.current = null;
    setStart(null);
    setDragDelta(null);
    setMeasurement(null);
    routing.cancel();
    clearHover();
    canvas.current?.focus();
  }, [focus, size, changeView]);
  useEffect(() => {
    setStart(null);
    setDragDelta(null);
    setMeasurement(null);
    pointer.current = null;
  }, [tool, doc.id]);
  useEffect(() => {
    const cancel = (e: KeyboardEvent) => {
      if (e.key === 'Escape'&&!document.querySelector('dialog[open]')) {
        setMarquee(null);
        setStart(null);
        setMeasurement(null);
        setDragDelta(null);
        pointer.current = null;
      }
    };
    window.addEventListener('keydown', cancel);
    return () => window.removeEventListener('keydown', cancel);
  }, []);
  function world(sx: number, sy: number, v = view): Point {
    return {
      x: v.cx + xDirection * ((sx - size.w / 2) / v.scale) * MM,
      y: v.cy - ((sy - size.h / 2) / v.scale) * MM,
    };
  }
  function snapped(p: Point): Point {
    const snapped = { x: snapNm(p.x, grid), y: snapNm(p.y, grid) };
    return tool === 'track'||tool==='measure'&&doc.kind==='pcb' ? routeAnchor(doc, p, snapped, view.scale, hidden, routing.currentLayer) : snapped;
  }
  function displacement(origin: Point, current: Point, shove: boolean): Point {
    if (shove) {
      return { x: snapNm(current.x - origin.x, grid), y: snapNm(current.y - origin.y, grid) };
    }
    const end = snapped(current);
    return { x: end.x - origin.x, y: end.y - origin.y };
  }
  function selectedHandleAt(pos: Point) {
    if (
      !doc.data.imported_kicad ||
      doc.read_only ||
      selection.length !== 1 ||
      tool === 'move_footprint'
    )
      return;
    const o = doc.data.objects.find((item) => item.id === selection[0]);
    if (!o || o.type !== 'track' || o.locked || objectIsHidden(o, hidden, doc)) return;
    let nearest = (6 * MM) / view.scale;
    // Leave room to grab the body even when the two endpoint hit areas would overlap.
    const start = handlePoint(o, 'start'), end = handlePoint(o, 'end');
    if (!handlePoint(o, 'mid') && start && end)
      nearest = Math.min(nearest, Math.hypot(end.x - start.x, end.y - start.y) / 3);
    let match: TrackHandle | undefined;
    for (const handle of handles) {
      const h = handlePoint(o, handle);
      if (!h) continue;
      const distance = Math.hypot(h.x - pos.x, h.y - pos.y);
      if (distance <= nearest) {
        nearest = distance;
        match = handle;
      }
    }
    return match && { object: o, kind: match };
  }
  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    function wheel(e: WheelEvent) {
      e.preventDefault();
      const r = el!.getBoundingClientRect(),
        sx = e.clientX - r.left,
        sy = e.clientY - r.top;
      const v = camera.current;
      const z = bound(v.scale * Math.exp(-bound(e.deltaY, -180, 180) * 0.005), 0.03, 800);
      changeView(
        {
          scale: z,
          cx: v.cx + xDirection * (sx - size.w / 2) * (1 / v.scale - 1 / z) * MM,
          cy: v.cy - (sy - size.h / 2) * (1 / v.scale - 1 / z) * MM,
        },
        true,
      );
    }
    el.addEventListener('wheel', wheel, { passive: false });
    return () => el.removeEventListener('wheel', wheel);
  }, [size, xDirection, changeView]);
  useLayoutEffect(() => {
    if (!size.w || !size.h) return;
    const el = canvas.current!,
      context = el.getContext('2d');
    if (!context) return;
    const ctx: CanvasRenderingContext2D = context;
    const ratio = window.devicePixelRatio || 1,
      W = size.w,
      H = size.h;
    if (el.width !== Math.round(W * ratio) || el.height !== Math.round(H * ratio)) {
      el.width = Math.round(W * ratio);
      el.height = Math.round(H * ratio);
    }
    const gpu = !contrast && graphics.renderer?.begin(ctx, doc.data, view, xDirection, ratio) ? graphics.renderer : undefined;
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    ctx.fillStyle = dark ? '#192129' : '#fcfbf5';
    ctx.fillRect(0, 0, W, H);
    const X = (x: number) => W / 2 + xDirection * ((x - view.cx) / MM) * view.scale,
      Y = (y: number) => H / 2 - ((y - view.cy) / MM) * view.scale;
    const line = (x: number, y: number, ex: number, ey: number, color: string, width = 1) => {
      ctx.beginPath();
      ctx.strokeStyle = color;
      ctx.lineWidth = width;
      ctx.moveTo(x, y);
      ctx.lineTo(ex, ey);
      ctx.stroke();
    };
    let gridStep = grid;
    while ((gridStep / MM) * view.scale < 10) gridStep *= 2;
    const step = (gridStep / MM) * view.scale,
      x0 = ((X(0) % step) + step) % step,
      y0 = ((Y(0) % step) + step) % step;
    ctx.fillStyle = dark ? '#34404b' : '#d2d4c7';
    // Keep antialiasing of a fractional dot from tinting translucent copper.
    const dot = Math.max(1,Math.round(ratio)) / ratio;
    for (let x = x0; x < W; x += step) {
      const px = Math.round(x * ratio) / ratio;
      for (let y = y0; y < H; y += step) ctx.fillRect(px, Math.round(y * ratio) / ratio, dot, dot);
    }
    const ink = dark ? '#d2d9de' : '#425963',
      accent = dark ? '#ed966e' : '#426e69';
    function object(obj: Partial<Obj>, selected = false, preview = false) {
      const o = obj as Obj;
      if (!preview && objectIsHidden(o,hidden,doc)) return;
      const x = X(o.x),
        y = Y(o.y),
        w = nmToMm(o.w) * view.scale,
        h = nmToMm(o.h) * view.scale;
      const copper = doc.kind === 'pcb' && ['pad', 'via', 'track', 'zone'].includes(o.type);
      const face = copper && (o.type==='via' || o.type==='pad') && !hidden.has(layer) && onCopperLayer(o,layer)
        ? layer : o.layer || 'Top Layer';
      const layerColor = copper ? copperColors.get(copperKey(face)) : undefined;
      const base = layerColor || (o.layer?.match(/bottom|B\.Cu/i) ? '#6e98d4' : accent);
      const color = preview
        ? '#459cd4'
        : selected
          ? '#5bb6ec'
          : copper && hoverNet && hoverNet === o.net
            ? brightenCopper(base)
            : base;
      if (gpu && !preview) {
        if (o.type === 'track' && o.x2 !== undefined && o.y2 !== undefined) {
          gpu.stroke(o.x,o.y,o.x2,o.y2,o.width || 160000,selected ? 1.3 : 0.65,color);
          return;
        }
        if (o.type === 'via' && (o.drill || 300000) <= (o.diameter || 500000)) {
          gpu.stroke(o.x,o.y,o.x,o.y,o.diameter || 500000,2,color);
          gpu.stroke(o.x,o.y,o.x,o.y,o.drill || 300000,0,'#192129');
          return;
        }
        gpu.flush();
      }
      ctx.save();
      ctx.globalAlpha = preview ? 0.72 : 1;
      ctx.strokeStyle = color;
      ctx.fillStyle = color;
      ctx.lineWidth = selected ? 2 : 1.5;
      ctx.lineCap = 'round';
      ctx.lineJoin = 'round';
      if (lines.has(o.type) && o.x2 !== undefined && o.y2 !== undefined) {
        line(
          x,
          y,
          X(o.x2),
          Y(o.y2),
          color,
          Math.max(selected ? 2.6 : 1.3, ((o.width || 160000) / MM) * view.scale),
        );
        if (o.type === 'pin') {
          ctx.beginPath();
          ctx.arc(x, y, 2.5, 0, 2 * Math.PI);
          ctx.stroke();
          ctx.font = '11px ui-monospace,monospace';
          ctx.fillText([o.number, o.name].filter(Boolean).join('  '), x + 4, y - 6);
        }
      } else if (o.type === 'zone' && Array.isArray(o.filled_polygons)) {
        ctx.globalAlpha *= selected ? 0.65 : 0.28;
        if (!gpu?.fill(o.filled_polygons, color, ctx.globalAlpha)) {
          ctx.beginPath();
          for (const poly of o.filled_polygons) { trace(poly); ctx.closePath(); }
          ctx.fill();
        }
        if (Array.isArray(o.points)) {
          ctx.globalAlpha = 0.85;
          ctx.setLineDash([4, 4]);
          ctx.beginPath(); trace(o.points); ctx.closePath(); ctx.stroke();
        }
      } else if (o.type === 'outline' && Array.isArray(o.points)) {
        ctx.beginPath(); trace(o.points); ctx.closePath(); ctx.stroke();
      } else if (o.type === 'zone' && Array.isArray(o.points) && o.points.length) {
        ctx.beginPath();
        trace(o.points as number[][]);
        ctx.closePath();
        ctx.globalAlpha *= 0.35;
        ctx.fill('evenodd');
      } else {
        ctx.translate(x, y);
        ctx.rotate((-(o.rotation || 0) * Math.PI) / 180);
        switch (o.type) {
          case 'no_connect':
            line(-4,-4,4,4,ink,1.4); line(-4,4,4,-4,ink,1.4); break;
          case 'junction':
          case 'via': {
            const radius = Math.max(2, (((o.diameter || 0.5 * MM) / MM) * view.scale) / 2);
            ctx.beginPath();
            ctx.arc(0, 0, radius, 0, Math.PI * 2);
            ctx.fill();
            if (o.type === 'via') {
              ctx.beginPath();
              ctx.fillStyle = dark ? '#192129' : '#fcfbf5';
              ctx.arc(
                0,
                0,
                Math.min(radius, (((o.drill || 0.3 * MM) / MM) * view.scale) / 2),
                0,
                Math.PI * 2,
              );
              ctx.fill();
            }
            break;
          }
          case 'pad':
            ctx.beginPath();
            if (o.shape === 'polygon') {
              tracePadPolygon(ctx, o.polygon_nm, view.scale / MM, -view.scale / MM);
            } else ctx.roundRect(-w/2,-h/2,w,h,
              o.shape === 'roundrect' ? Math.min(w,h)*Number(o.roundrect_rratio ?? 250000)/1e6 :
              ['circle','oval','round','oblong'].includes(String(o.shape)) ? Math.min(w,h)/2 : 0);
            ctx.fill();
            if (o.drill) {
              const dx=Number(o.drill_x ?? o.drill) / MM * view.scale;
              const dy=Number(o.drill_y ?? o.drill) / MM * view.scale;
              ctx.fillStyle=dark ? '#192129' : '#fcfbf5';
              ctx.beginPath(); ctx.roundRect(-dx/2,-dy/2,dx,dy,Math.min(dx,dy)/2); ctx.fill();
            }
            if (w > 12 && h > 8 && !o.drill) {
              ctx.fillStyle = '#512f23';
              ctx.font = Math.min(13, h * 0.7) + 'px ui-monospace,monospace';
              ctx.textAlign = 'center';
              ctx.fillText(o.number || '', 0, 4);
            }
            break;
          case 'outline':
          case 'keepout':
          case 'model3d':
            ctx.strokeStyle = selected ? color : o.type === 'keepout' ? '#c97dad' : '#c4aa63';
            if (o.type !== 'outline') ctx.setLineDash([5, 3]);
            ctx.strokeRect(-w / 2, -h / 2, w, h);
            break;
          case 'body':
          case 'component':
          case 'footprint': {
            const bw = w || view.scale * 4,
              bh = h || view.scale * 3;
            const symbol = Array.isArray(o.pins) && o.pins.length===2 ? symbolPaths[String(o.symbol_kind)] : undefined;
            if (symbol) {
              ctx.save();
              ctx.scale(view.scale,view.scale);
              ctx.lineWidth = 1.5 / view.scale;
              ctx.stroke(new Path2D(symbol));
              ctx.restore();
            } else {
              ctx.fillStyle = dark ? 'rgba(114,148,151,.13)' : '#fbf4d5';
              ctx.fillRect(-bw / 2, -bh / 2, bw, bh);
              ctx.strokeRect(-bw / 2, -bh / 2, bw, bh);
            }
            if (Array.isArray(o.pins))
              for (const pin of o.pins) {
                const px = (pin.x / MM) * view.scale,
                  py = (-pin.y / MM) * view.scale,
                  bx = (pin.x2 / MM) * view.scale,
                  by = (-pin.y2 / MM) * view.scale;
                line(px, py, bx, by, color, 1.2);
                ctx.strokeStyle = color;
                ctx.beginPath();
                ctx.arc(px, py, 2, 0, Math.PI * 2);
                ctx.stroke();
                ctx.fillStyle = ink;
                ctx.font =
                  Math.min(12, Math.max(7, view.scale * 0.44)) + 'px ui-monospace,monospace';
                ctx.textAlign = px < bx ? 'left' : 'right';
                if (!symbol) ctx.fillText(String(pin.name || ''), bx + (px < bx ? 3 : -3), by + 3);
                ctx.textAlign = 'center';
                ctx.fillText(String(pin.number || ''), (px + bx) / 2, (py + by) / 2 - 3);
              }
            ctx.fillStyle = selected ? color : ink;
            ctx.textAlign = 'center';
            ctx.font = '12px ui-monospace,monospace';
            ctx.fillText([o.name, o.value].filter(Boolean).join('  '), 0, -bh / 2 - 6);
            break;
          }
          case 'power':
            line(0, 0, 0, -13, color);
            line(-6, -13, 6, -13, color);
            ctx.font = '12px ui-monospace,monospace';
            ctx.fillText(String(o.name || 'VCC'), 8, -10);
            break;
          default:
            ctx.font = '13px ui-monospace,monospace';
            ctx.fillText(String(o.text || o.name || o.number || o.type), 2, -3);
        }
      }
      ctx.restore();
    }
    const trace = (pts: number[][]) => {
      ctx.moveTo(X(pts[0][0]), Y(pts[0][1]));
      for (let j = 1; j < pts.length; j++) ctx.lineTo(X(pts[j][0]), Y(pts[j][1]));
    };
    const gesture = pointer.current;
    const drag =
      gesture?.committingAtRevision !== undefined && gesture.committingAtRevision !== doc.revision
        ? null
        : gesture;
    const moving = new Set(dragDelta && !drag?.shove ? drag?.moveIds : []);
    const movedPreview = new Set(routePreview?.routed ? routePreview.moved_objects?.map((o) => o.id) : []);
    if (dragPreview?.routed) {
      for (const o of [...dragPreview.segments, ...dragPreview.moved_objects]) movedPreview.add(o.id);
      for (const id of dragPreview.removed_ids ?? []) movedPreview.add(id);
    }
    const handle = dragDelta && !drag?.shove ? drag?.handle : undefined;
    const trackPoint = (o: Obj, kind: TrackHandle): Point | null => {
      const p = handlePoint(o, kind);
      if (!p || !handle || handle.object.id !== o.id || handle.kind !== kind || !dragDelta)
        return p;
      return { x: p.x + dragDelta.x, y: p.y + dragDelta.y };
    };
    function traceEditedTrack(o: Obj) {
      const start = trackPoint(o, 'start')!,
        mid = trackPoint(o, 'mid'),
        end = trackPoint(o, 'end')!;
      const ax = X(start.x),
        ay = Y(start.y);
      ctx.moveTo(ax, ay);
      if (mid) {
        // Compute the circumcircle in screen coordinates so back-side mirroring
        // also reverses its sweep. Keep a straight preview for collinear points.
        const bx = X(mid.x) - ax,
          by = Y(mid.y) - ay,
          cx = X(end.x) - ax,
          cy = Y(end.y) - ay;
        const cross = bx * cy - by * cx;
        if (Math.abs(cross) > 1e-7) {
          const b2 = bx * bx + by * by,
            c2 = cx * cx + cy * cy;
          const ox = (b2 * cy - c2 * by) / (2 * cross),
            oy = (bx * c2 - cx * b2) / (2 * cross);
          ctx.arc(
            ax + ox,
            ay + oy,
            Math.hypot(ox, oy),
            Math.atan2(-oy, -ox),
            Math.atan2(cy - oy, cx - ox),
            cross < 0,
          );
          return;
        }
      }
      ctx.lineTo(X(end.x), Y(end.y));
    }
    const translateDrag = () =>
      ctx.translate(
        xDirection * nmToMm(dragDelta?.x) * view.scale,
        -nmToMm(dragDelta?.y) * view.scale,
      );
    if (doc.data.drawing?.length) {
      ctx.lineCap = 'round';
      ctx.lineJoin = 'round';
      for (const p of doc.data.drawing) {
        if (p.owner && movedPreview.has(p.owner)) continue;
        if (hidden.has(p.layer) || p.drill_layers?.every(l => hidden.has(l))) continue;
        const translate = !!p.owner && moving.has(p.owner);
        const lit = !!hoverNet && p.net === hoverNet;
        const color = lit ? brightenCopper(p.color) : p.color;
        if (gpu && p.layer.endsWith('.Cu') && p.type==='path' && !p.fill && !p.closed && p.width
          && !translate && !(handle && p.owner === handle.object.id) && p.pts && p.pts.length>1
          && (p.opacity ?? 1) === 1 && /^#[0-9a-f]{6}$/i.test(color)) {
          for (let j=1;j<p.pts.length;j++) {
            gpu.stroke(p.pts[j-1][0],p.pts[j-1][1],p.pts[j][0],p.pts[j][1],p.width,0,color);
          }
          continue;
        }
        gpu?.flush();
        if (translate) {
          ctx.save();
          translateDrag();
        }
        ctx.globalAlpha = (p.opacity ?? 1) * (contrast && p.layer!==layer && !lit ? 0.17 : 1);
        ctx.beginPath();
        ctx.strokeStyle = color;
        ctx.fillStyle = color;
        if (handle && p.owner === handle.object.id) {
          traceEditedTrack(handle.object);
        } else if (p.type === 'circle' && p.x !== undefined && p.y !== undefined) {
          ctx.arc(X(p.x), Y(p.y), nmToMm(p.r) * view.scale, 0, 2 * Math.PI);
        } else if (p.pts?.length) {
          trace(p.pts);
          if (p.type === 'polygon' || p.closed) ctx.closePath();
        }
        if (p.fill || p.type === 'polygon') ctx.fill('evenodd');
        else {
          ctx.lineWidth = p.width ? nmToMm(p.width) * view.scale : 1 / ratio;
          ctx.stroke();
        }
        if (translate) ctx.restore();
      }
    }
    gpu?.flush();
    ctx.globalAlpha = 1;
    const chosen = moving.size ? moving : new Set(selection);
    for (const o of doc.data.objects) {
      if (movedPreview.has(o.id)) continue;
      if (doc.data.drawing?.length) {
        if (!chosen.has(o.id) || objectIsHidden(o, hidden, doc)) continue;
        ctx.save();
        if (moving.has(o.id)) translateDrag();
        ctx.strokeStyle = '#73ceff';
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        if (o.contours?.length) {
          for (const pts of o.contours) {
            if (!pts.length) continue;
            trace(pts);
            ctx.closePath();
          }
        } else if (o.type === 'pad' && o.shape === 'polygon' && o.polygon_nm?.length) {
          trace(boardPadPolygon(o));
          ctx.closePath();
        } else if (o.pts?.length) {
          if (handle?.object.id === o.id) traceEditedTrack(o);
          else trace(o.pts);
          ctx.lineWidth = nmToMm(o.width) * view.scale + 1.5;
        } else if (o.type === 'via') {
          ctx.arc(X(o.x), Y(o.y), (nmToMm(o.diameter) * view.scale) / 2, 0, Math.PI * 2);
        } else if (o.bounds_nm) {
          const [x0, y0, x1, y1] = o.bounds_nm;
          ctx.setLineDash([4, 3]);
          ctx.rect(X(x0), Y(y0), X(x1) - X(x0), Y(y1) - Y(y0));
        }
        ctx.stroke();
        if (selecting && o.type === 'track' && !o.locked && !doc.read_only && chosen.size === 1) {
          ctx.fillStyle = '#192129';
          ctx.lineWidth = 1.5;
          for (const h of handles) {
            const p = trackPoint(o, h);
            if (!p) continue;
            const x = X(p.x),
              y = Y(p.y);
            ctx.fillRect(x - 3, y - 3, 6, 6);
            ctx.strokeRect(x - 3, y - 3, 6, 6);
          }
        }
        ctx.restore();
      } else {
        if(contrast && !chosen.has(o.id) && !onCopperLayer(o,layer))ctx.globalAlpha=0.17;
        object(
          dragDelta && moving.has(o.id) ? { ...o, ...moveObject(o, dragDelta.x, dragDelta.y) } : o,
          chosen.has(o.id),
        );
        ctx.globalAlpha=1;
      }
    }
    gpu?.flush();
    const gpuActive = gpu && (gpu.triangles || gpu.segments);
    if (backend.current) {
      backend.current.textContent = gpuActive ? (gpu.software ? t('WebGL2 软件','WebGL2 software') : 'WebGL2') : 'Canvas 2D';
      backend.current.title = graphics.reason || (gpuActive
        ? t('覆铜三角形 ','Zone triangles') + gpu.triangles + t(' · 线段和圆形实例 ','· Line and circle instances') + gpu.segments
        : t('当前视图使用 Canvas 2D','Rendering with Canvas 2D'));
    }
    if (focus) {
      ctx.save();
      ctx.strokeStyle = dark ? '#ffcf70' : '#a85c00';
      ctx.lineWidth = 2;
      for (const [x, y] of focus.locations) {
        const px = X(x),
          py = Y(y);
        ctx.beginPath();
        ctx.arc(px, py, 10, 0, 2 * Math.PI);
        ctx.moveTo(px - 15, py);
        ctx.lineTo(px - 5, py);
        ctx.moveTo(px + 5, py);
        ctx.lineTo(px + 15, py);
        ctx.moveTo(px, py - 15);
        ctx.lineTo(px, py - 5);
        ctx.moveTo(px, py + 5);
        ctx.lineTo(px, py + 15);
        ctx.stroke();
      }
      ctx.restore();
    }
    if (props.airwires.length) {
      ctx.save();
      ctx.setLineDash([4, 5]);
      for (const wire of props.airwires) {
        const active = wire.net === routing.draft?.net || wire.object_ids.some((id) => selection.includes(id));
        ctx.globalAlpha = active ? 0.95 : 0.5;
        line(X(wire.from.x), Y(wire.from.y), X(wire.to.x), Y(wire.to.y), active ? '#f3d16c' : '#8da6b4', active ? 1.5 : 1);
      }
      ctx.restore();
    }
    if (tool==='track'&&source==='smart') {
      ctx.save();
      for (const region of doc.data.rules?.width_policy?.regions??[]) {
        if (region.enabled===false || (region.net&&region.net!==widthNet) ||
          (region.layer&&region.layer!==copperLayer(routing.currentLayer))) continue;
        const l=X(region.x1),r=X(region.x2),top=Y(region.y2),bottom=Y(region.y1);
        ctx.setLineDash([5,4]);ctx.strokeStyle='#65e0cc';ctx.fillStyle='#65e0cc1a';
        ctx.fillRect(l,top,r-l,bottom-top);ctx.lineWidth=1;ctx.strokeRect(l,top,r-l,bottom-top);
        ctx.fillStyle='#65e0cc';ctx.font='12px system-ui';
        ctx.fillText(region.name,Math.min(l,r)+4,top-6);
      }
      ctx.restore();
    }
    if (marquee) {
      ctx.save();
      const {a,b}=marquee;
      ctx.setLineDash(filter.match==='touch'?[4,3]:[]);
      ctx.strokeStyle='#63dcd5';ctx.fillStyle='#63dcd523';ctx.lineWidth=1;
      ctx.fillRect(a.x,a.y,b.x-a.x,b.y-a.y);ctx.strokeRect(a.x,a.y,b.x-a.x,b.y-a.y);
      ctx.restore();
    }
    if (routing.draft || dragPreview?.routed) {
      ctx.save();
      const previewObject = (o: Obj, moved = false) => {
        if (objectIsHidden(o, hidden, doc)) return;
        ctx.setLineDash(moved ? [6, 3] : []);
        const color = moved ? '#ffc176' : copperColors.get(copperKey(o.layer || 'F.Cu')) || '#f0a894';
        if (o.type === 'via') {
          ctx.strokeStyle = '#8de1ca';
          ctx.lineWidth = 2;
          ctx.beginPath();
          ctx.arc(X(o.x), Y(o.y), Math.max(4, nmToMm(o.diameter) * view.scale / 2), 0, 2 * Math.PI);
          ctx.stroke();
          ctx.beginPath();
          ctx.arc(X(o.x), Y(o.y), Math.max(1, nmToMm(o.drill) * view.scale / 2), 0, 2 * Math.PI);
          ctx.stroke();
        } else if (o.type === 'track' && o.mid_x !== undefined && o.pts?.length) {
          ctx.beginPath();
          trace(o.pts);
          ctx.strokeStyle = color;
          ctx.lineWidth = Math.max(2, nmToMm(o.width) * view.scale);
          ctx.stroke();
        } else if (o.type === 'track' && o.x2 !== undefined && o.y2 !== undefined) {
          line(X(o.x), Y(o.y), X(o.x2), Y(o.y2), color, Math.max(2, nmToMm(o.width) * view.scale));
        }
      };
      if (dragPreview?.routed) {
        for (const o of dragPreview.segments) previewObject(o);
        for (const o of dragPreview.moved_objects) previewObject(o, true);
      } else if (routePreview?.routed) {
        for (const o of routePreview.segments) previewObject(o);
        for (const o of routePreview.moved_objects || []) previewObject(o, true);
      } else if (routing.draft) {
        const path = [routing.draft.start, ...routing.draft.waypoints, ...(cursor ? [cursor] : [])];
        ctx.setLineDash([5, 4]);
        for (let i = 1; i < path.length; i++)
          line(X(path[i - 1].x), Y(path[i - 1].y), X(path[i].x), Y(path[i].y), routePreview ? '#ee9287' : '#93aebd', 2);
      }
      ctx.restore();
    }
    if (cursor && !selecting && tool !== 'pan' && tool !== 'measure' && !doc.read_only) {
      const a = start || cursor;
      if (tool !== 'track' && (start || (!lines.has(tool) && !rectangles.has(tool))))
        object(makeObject(tool, doc, a, cursor, layer), false, true);
      line(X(cursor.x) - 8, Y(cursor.y), X(cursor.x) + 8, Y(cursor.y), '#52869b');
      line(X(cursor.x), Y(cursor.y) - 8, X(cursor.x), Y(cursor.y) + 8, '#52869b');
    }
    const measure = tool === 'measure' && start && cursor ? [start, cursor] : measurement;
    if (measure) {
      const [a, b] = measure;
      line(X(a.x), Y(a.y), X(b.x), Y(b.y), '#4da6c2', 2);
      ctx.font = '12px ui-monospace,monospace';
      ctx.fillStyle = '#3c8daf';
      ctx.fillText(routeText(Math.hypot(a.x - b.x, a.y - b.y)) + ' ' + unit, X(b.x) + 7, Y(b.y) - 5);
    }
    if (routing.draft) {
      ctx.save();ctx.strokeStyle='#67f0cf';ctx.lineWidth=2;
      for(const pt of [routing.draft.start,...routing.draft.waypoints]) {
        ctx.beginPath();ctx.arc(X(pt.x),Y(pt.y),pt===routing.draft.start?8:4,0,Math.PI*2);ctx.stroke();
      }
      ctx.restore();
    }
    const ox = X(0),
      oy = Y(0);
    line(ox - 6, oy, ox + 6, oy, dark ? '#7c9099' : '#a5aaa0');
    line(ox, oy - 6, ox, oy + 6, dark ? '#7c9099' : '#a5aaa0');
    ctx.fillStyle = dark ? '#26303b' : '#ebece4';
    ctx.fillRect(0, 0, W, 21);
    ctx.fillRect(0, 0, 23, H);
    let tick = 1;
    while (tick * view.scale < 60) tick *= 2;
    while (tick * view.scale > 140) tick /= 2;
    ctx.font = '10px ui-monospace,monospace';
    ctx.fillStyle = dark ? '#a4b0bc' : '#58696c';
    ctx.textAlign = 'left';
    const left = view.cx / MM - W / 2 / view.scale,
      right = view.cx / MM + W / 2 / view.scale,
      top = view.cy / MM + H / 2 / view.scale;
    for (let x = Math.ceil(left / tick) * tick; x <= right; x += tick) {
      const px = X(x * MM);
      if (px > 23) {
        line(px, 15, px, 20, '#7b8991');
        ctx.fillText(String(Number(x.toFixed(3))), px + 3, 12);
      }
    }
    for (let y = Math.floor(top / tick) * tick; Y(y * MM) < H; y -= tick) {
      const py = Y(y * MM);
      if (py > 24) {
        line(17, py, 23, py, '#7b8991');
        ctx.save();
        ctx.translate(12, py - 3);
        ctx.rotate(-Math.PI / 2);
        ctx.fillText(String(Number(y.toFixed(3))), 0, 0);
        ctx.restore();
      }
    }
    el.dataset.view = JSON.stringify({
      document_id: doc.id,
      revision: doc.revision,
      grid_nm: grid,
      center_nm: [view.cx, view.cy],
      nm_per_px: MM / view.scale,
      size_px: [W, H],
      hidden_layers: boardLayers(doc).map(l=>typeof l==='string'?l:l.name).filter(n=>hidden.has(n)),
      mirrored_x: mirrored,
      ...(doc.kind === 'pcb' && {
        active_layer: layer,
        render_backend: gpuActive ? (gpu.software ? 'webgl2-software' : 'webgl2') : 'canvas2d',
        gpu_triangles: gpu?.triangles || 0,
        gpu_instances: gpu?.segments || 0,
        board_face: mirrored ? 'back' : 'front',
        route_style: props.routeStyle,
      }),
      hovered_net: hoverNet || null,
      selection,
      diagnostic_locations_nm: focus?.locations || [],
      airwire_count: props.airwires.length,
      route_draft: routing.draft ? { ...routing.draft, current_layer: routing.currentLayer } : null,
      route_preview: routing.draft && routePreview ? { routed: routePreview.routed, segments: routePreview.segments, moved_objects: routePreview.moved_objects || [] } : null,
      route_mode: props.routeMode, width_source:source, width_locked:widthLocked, inherit_id:inherited?.id,
      necks:routePreview?.necks, high_contrast:contrast, measurement_nm:measure,
      selection_filter:filter,
      drag_preview: dragPreview,
    });
  }, [
    doc,
    graphics,
    size,
    view,
    cursor,
    start,
    tool,
    layer,
    selection,
    hidden,
    dragDelta,
    measurement, unit,
    grid,
    dark,
    routePreview,
    dragPreview,
    props.routeStyle,
    hoverNet,
    mirrored,
    focus,
    routing.draft,
    routing.currentLayer,
    props.airwires,
    props.routeMode, filter, marquee, contrast, source, widthLocked, inherited, widthNet,
  ]);
  const coords = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  const displayLayer=copperLayer(routing.currentLayer);
  const showWidth=doc.kind==='pcb'&&tool==='track'&&!doc.read_only;
  const measure=tool==='measure'&&start&&cursor?[start,cursor]:measurement;
  const captionAtTop=cursor&&size.h/2-((cursor.y-view.cy)/MM)*view.scale>size.h-85;
  const toggleWidth=()=>{
    if(!showWidth)props.onRouteTool?.();
    setExpanded(v=>!v);setShowFilter(false);canvas.current?.focus();
  };
  const rerouteTarget = !doc.read_only&&!doc.data.imported_kicad&&replaceable(pickedTrack) ? pickedTrack : undefined;
  function replaceTrack(track:Obj,dx=0,dy=0) {
    setBlocked(null);
    setReroute({track,dx,dy,document_id:doc.id,revision:doc.revision});
  }
  const routeControls = (
    doc.kind === 'pcb' && <div className="routing-controls" aria-label={t('PCB 布线控制','PCB routing controls')}>
        <button onClick={props.onConnections}>{t('未连接','Unrouted')} {props.unconnectedCount ?? '…'}</button>
        {selecting&&<button aria-pressed={filter.enabled||showFilter} onClick={()=>setShowFilter(v=>!v)}>
          <Icon name="ui/scan" size={14}/>{t('选择过滤','Filter')}</button>}
        {selecting&&rerouteTarget&&<button onClick={()=>replaceTrack(rerouteTarget)}><Icon name="ui/route" size={14}/>{t('局部重布','Local reroute')}</button>}
        <button title={t('高对比度 · Shift H','High contrast · Shift H')} aria-pressed={contrast} onClick={()=>setContrast(v=>!v)}>
          <Icon name="ui/layers-3" size={14}/>{t('高对比','Contrast')}</button>
        {!doc.read_only && (tool === 'select' || tool === 'edit_track') && (
          <label>{t('拖动模式','Drag')}<select aria-label={t('拖动模式','Drag mode')} value={props.dragMode}
            onChange={(e) => props.onDragMode(e.target.value as 'direct' | 'shove')}>
            <option value="shove">{t('推挤','Shove')}</option><option value="direct">{t('直接移动','Direct')}</option>
          </select></label>
        )}
        {!doc.read_only&&!doc.data.imported_kicad&&props.dragMode==='shove'&&(tool==='select'||tool==='edit_track')&&<>
          <label title={t('允许未锁定的过孔连同端点一起让位','Allow unlocked vias to move with connected tracks')}>
            <input type="checkbox" checked={shoveVias} onChange={event=>setShoveVias(event.target.checked)}/>{t('推挤过孔','Shove vias')}</label>
          <label title={t('松开时应用预览验证过的实际位移','Apply the last verified delta on release')}>
            <input type="checkbox" checked={partial} onChange={e=>setPartial(e.target.checked)}/>{t('受限移动','Partial')}</label>
        </>}
        {!doc.read_only&&<button className="width-trigger" aria-pressed={expanded} onClick={toggleWidth}>
          <Icon name="ui/sliders-horizontal" size={14}/>{showWidth?sourceName(source)+' · '+routeText(liveWidth??manualValue)+' '+unit:t('线宽来源','Width source')} <kbd>{widthKey}</kbd>
        </button>}
        {showWidth&&<span>{displayLayer}</span>}
        <label className="render-backend" title={t('复杂板图自动启用 WebGL2，必要时回退到 Canvas 2D','Auto uses WebGL2 on complex boards, with a Canvas fallback')}>
          {t('渲染','Render')}<select aria-label={t('PCB 渲染后端','PCB renderer')} value={props.graphicsMode}
            onChange={e=>props.onGraphicsMode(e.target.value as GraphicsMode)}>
            <option value="auto">{t('自动','Auto')}</option>
            <option value="webgl2">GPU · WebGL2</option>
            <option value="canvas2d">Canvas 2D</option>
          </select>
          <span ref={backend} aria-label={t('当前渲染后端','Current renderer')}/>
        </label>
      </div>
  );
  const inspector=showWidth&&<RouteInspector doc={doc} widthKey={widthKey} layer={routing.currentLayer} net={widthNet}
    preview={routePreview} source={source} choose={choose} manual={manual} setManual={setManual}
    lockedTarget={lockedTarget} lock={toggleLock} expanded={expanded} toggle={toggleWidth}
    inheritId={inherited?.id} tracks={connected} selectTrack={setInheritId}
    original={original} liveWidth={liveWidth} openRules={props.onOpenRules} review={props.onWidthReview}
    resolved={resolved}>
    <label>{t('模式','Mode')}<select aria-label={t('布线模式','Routing mode')} value={props.routeMode} onChange={(e) => props.onRouteMode(e.target.value as RouteMode)}>
      {routeModes.map(([value, name]) => <option key={value} value={value}>{t(name,{direct:'Direct',walkaround:'Walk around',shove:'Shove'}[value])}</option>)}
    </select></label>
    <label>{t('角度','Angles')}<select aria-label={t('布线角度','Routing angle')} value={props.routeStyle} onChange={(e) => props.onRouteStyle(e.target.value as '45' | 'orthogonal')}>
      <option value="45">45°</option><option value="orthogonal">{t('直角','Orthogonal')}</option>
    </select></label>
    {copperNames(doc.data).length > 2 && <label>{t('换层过孔','Routing via')}
      <select value={viaType} onChange={e=>setViaType(e.target.value as ViaType)}>
        <option value="through">{t('通孔','Through')}</option>
        <option value="blind">{t('盲孔','Blind')}</option>
        <option value="buried">{t('埋孔','Buried')}</option>
        <option value="micro">{t('微孔','Microvia')}</option>
      </select>
    </label>}
    {([['via_diameter',t('过孔直径','Via diameter')],['via_drill',t('孔径','Drill')]] as const).map(([field,name])=><label key={field}>{name} · {unit}
      <input type="number" min="0.001" step="0.05" aria-label={name+' ('+unit+')'} value={lengthText(routeDimensions[field])}
        onChange={e=>setRouteDimensions({...routeDimensions,[field]:parseLength(e.target.value)??0})}/>
    </label>)}
    {routing.draft&&<small>{t('起点','Anchor')}　{lengthText(routing.draft.start.x)}, {lengthText(routing.draft.start.y)} {unit}</small>}
  </RouteInspector>;
  const draftActions=routing.draft&&<div className={'draft-actions '+(captionAtTop?'at-top':'')}>
    <span>{t('起点已锁定','Anchor set')} · {displayLayer}</span>
    <button onClick={() => {routing.back();canvas.current?.focus()}}>{t('退一步','Back')} ⌫</button>
    <button title={t('在最后确认的点换层','Switch at last confirmed point')} onClick={() => {
      routing.switchLayer(routing.draft!.waypoints.at(-1) || routing.draft!.start);
      canvas.current?.focus();
    }}>{t('换层','Via')} V</button>
    <button title={t('提交到最后确认的点','Finish at last confirmed point')} onClick={() => {
      void routing.finish(routing.draft!.waypoints.at(-1) || routing.draft!.start);
      canvas.current?.focus();
    }}>{t('完成','Finish')} Enter</button>
    <button onClick={() => {routing.cancel();canvas.current?.focus()}}>{t('取消','Cancel')} Esc</button>
  </div>;

  return (
    <div className="editor-surface">
      {routeControls}
      <div className={'editor-canvas ' + (dark ? 'dark' : 'light')} ref={box}>
      <canvas
        ref={canvas}
        aria-label={doc.name + t(' 设计画布','design canvas')}
        tabIndex={0}
        style={{ cursor: tool === 'pan' ? 'grab' : selecting ? 'default' : 'crosshair' }}
        onKeyDown={(e) => {
          if (tool !== 'track' || !routing.draft || e.metaKey || e.ctrlKey) return;
          if (['v', 'V', 'Enter', 'Escape', 'Backspace'].includes(e.key)) {
            e.preventDefault();
            e.stopPropagation();
            if (e.key.toLowerCase() === 'v') routing.switchLayer();
            if (e.key === 'Enter') void routing.finish();
            if (e.key === 'Escape') routing.cancel();
            if (e.key === 'Backspace') routing.back();
          }
        }}
        onDoubleClick={() => { if (tool === 'track') void routing.finish(); }}
        onContextMenu={(e) => {
          e.preventDefault();
          // macOS emits a context-menu event after Control-click. Do not
          // open the context menu over the overlap chooser for this action.
          if (doc.kind==='pcb'&&selecting&&(e.ctrlKey||e.metaKey))return;
          const box = e.currentTarget.getBoundingClientRect(),
            hit = hitTest(
              doc,
              world(e.clientX - box.left, e.clientY - box.top),
              view.scale,
              hidden,
              tool, filter,
            );
          if (hit && !selection.includes(hit.id)) props.onSelect([hit.id]);
          props.onContext({ x: e.clientX, y: e.clientY });
        }}
        onPointerDown={async (e) => {
          if (e.button === 2 || pointer.current?.committingAtRevision !== undefined) return;
          clearHover();
          setOverlap(null);setBlocked(null);setShowFilter(false);
          e.currentTarget.focus();
          e.currentTarget.setPointerCapture(e.pointerId);
          const s = coords(e),
            p = world(s.x, s.y),
            snap = snapped(p),
            pan = e.button === 1 || tool === 'pan' || e.altKey;
          if (pan) {
            pointer.current = { p, screen: s, view, pan: true, moveIds: [] };
            return;
          }
          if (selecting) {
            const shoveDrag = doc.kind === 'pcb' && props.dragMode === 'shove' && tool !== 'move_footprint' && !doc.read_only;
            const target = (ids: string[], handle?: TrackHandle) => ({
              ids: [...ids],
              shove_vias: !doc.data.imported_kicad && shoveVias,
              handle,
              style: props.routeStyle,
              document_id: doc.id,
              expected_revision: doc.revision,
            });
            const handle = !e.shiftKey && !e.ctrlKey && !e.metaKey && !filter.chooseOverlap && selectedHandleAt(p);
            if (handle && eligible(handle.object,filter)) {
              pointer.current = { p: shoveDrag ? p : snap, screen: s, view, pan: false, moveIds: [], handle,
                shove: shoveDrag ? target([handle.object.id], handle.kind) : undefined };
              return;
            }
            const candidates:Obj[]|undefined=doc.kind==='pcb'&&(e.metaKey||e.ctrlKey||filter.chooseOverlap)?[]:undefined;
            const hit=hitTest(doc,p,view.scale,hidden,tool,filter,candidates);
            if(candidates?.length&&candidates.length>1){
              setOverlap({x:bound(s.x,5,Math.max(5,size.w-273)),y:bound(s.y,5,Math.max(5,size.h-283)),
                objects:candidates.sort((a,b)=>Number(b===hit)-Number(a===hit))});
              return;
            }
            if(!hit&&doc.kind==='pcb'){
              pointer.current={p,screen:s,view,pan:false,moveIds:[],frame:{additive:e.shiftKey,prior:selection}};
              return;
            }
            const next = hit
              ? e.shiftKey
                ? selection.includes(hit.id)
                  ? selection.filter((id) => id !== hit.id)
                  : [...selection, hit.id]
                : selection.includes(hit.id)
                  ? selection
                  : [hit.id]
              : [];
            props.onSelect(next);
            let ids = next;
            if (doc.data.imported_kicad) {
              const editableIds = new Set<string>();
              for (const id of next) {
                let obj = doc.data.objects.find((o) => o.id === id);
                // A click inspects the land. Dragging a land carries its package.
                if (obj?.type === 'pad') {
                  const parent = obj.parent;
                  obj = doc.data.objects.find((o) => o.id === parent);
                }
                if (obj && canMoveBoardObject(obj)) editableIds.add(obj.id);
              }
              ids = [...editableIds];
            }
            // A selection containing tracks must be validated as a unit. Never
            // silently drop locked members or move a track through the raw edit path.
            const canDrag = !doc.read_only && hit && next.includes(hit.id);
            const dragTracks = shoveDrag && canDrag && doc.data.objects.some((o) =>
              o.type === 'track' && next.includes(o.id));
            pointer.current = {
              p: dragTracks ? p : snap,
              screen: s,
              view,
              pan: false,
              moveIds: canDrag ? (dragTracks ? next : ids) : [],
              shove: dragTracks ? target(next) : undefined,
            };
            return;
          }
          if (tool === 'measure') {
            if (start) {
              setMeasurement([start, snap]);
              setStart(null);
            } else {
              setStart(snap);
              setMeasurement(null);
            }
            return;
          }
          if (doc.read_only || placing.current) return;
          if (tool === 'track' && doc.kind === 'pcb') {
            setCursor(snap);
            if(!routing.draft)setAnchor({point:snap,layer:routing.currentLayer});
            routing.click(snap, routeTerminalAt(doc, snap, routing.currentLayer));
            return;
          }
          if (lines.has(tool) || rectangles.has(tool)) {
            if (!start) {
              setStart(snap);
              return;
            }
            if (start.x === snap.x && start.y === snap.y) return;
            if (rectangles.has(tool) && (start.x === snap.x || start.y === snap.y)) return;
            placing.current = true;
            try {
              if (await props.onPlace(makeObject(tool, doc, start, snap, layer)))
                setStart(tool === 'wire' || tool === 'track' ? snap : null);
            } finally {
              placing.current = false;
            }
          } else {
            placing.current = true;
            try {
              await props.onPlace(makeObject(tool, doc, snap, snap, layer));
            } finally {
              placing.current = false;
            }
          }
        }}
        onPointerMove={(e) => {
          const s = coords(e),
            p = world(s.x, s.y),
            snap = snapped(p),
            drag = pointer.current;
          if (drag?.committingAtRevision !== undefined) return;
          if (!drag && doc.kind === 'pcb') {
            hoverScreen.current = s;
            setHoverNet(netAt(p, hidden, layer));
          }
          if(drag?.frame){setMarquee({a:drag.screen,b:s});return}
          if (drag?.pan) {
            changeView(
              {
                ...drag.view,
                cx: drag.view.cx - xDirection * ((s.x - drag.screen.x) / drag.view.scale) * MM,
                cy: drag.view.cy + ((s.y - drag.screen.y) / drag.view.scale) * MM,
              },
              true,
            );
            return;
          }
          if (drag && (drag.moveIds.length || drag.handle)) {
            const { x, y } = displacement(drag.p, p, !!drag.shove);
            setDragDelta((prior) => prior?.x === x && prior.y === y ? prior : { x, y });
          }
          if (!selecting && tool !== 'pan')
            setCursor((current) =>
              current?.x === snap.x && current.y === snap.y ? current : snap,
            );
          props.onPosition(p);
        }}
        onPointerUp={async (e) => {
          const drag = pointer.current;
          if (e.button === 2 || drag?.committingAtRevision !== undefined) return;
          if(drag?.frame) {
            const end=coords(e),b=world(end.x,end.y);
            const hits=Math.hypot(end.x-drag.screen.x,end.y-drag.screen.y)<3?[]:
              doc.data.objects.filter(o=>!objectIsHidden(o,hidden,doc)&&eligible(o,filter)
                && (tool!=='edit_track'||o.type==='track')
                && (tool!=='move_footprint'||o.type==='footprint')
                && inFrame(o,objectBounds(o),drag.p,b,filter.match)).map(o=>o.id);
            props.onSelect(drag.frame.additive?[...new Set([...drag.frame.prior,...hits])]:hits);
            setMarquee(null);pointer.current=null;return;
          }
          if (drag && (drag.moveIds.length || drag.handle)) {
            const s = coords(e);
            const { x: dx, y: dy } = displacement(drag.p, world(s.x, s.y), !!drag.shove);
            if (dx || dy) {
              drag.committingAtRevision = doc.revision;
              setDragDelta({ x: dx, y: dy });
              if (drag.shove) {
                drag.awaitingPreview = true;
                return;
              }
              if (drag.handle) {
                const { object, kind } = drag.handle;
                const [kx, ky] = handleKeys[kind],
                  anchor = handlePoint(object, kind)!;
                await props.onEdit(object.id, { [kx]: anchor.x + dx, [ky]: anchor.y + dy });
              } else {
                props.onSelect(drag.moveIds);
                await props.onMove(drag.moveIds, dx, dy);
              }
            }
          }
          if (pointer.current === drag) {
            pointer.current = null;
            setDragDelta(null);
          }
        }}
        onPointerCancel={() => {
          setMarquee(null);
          pointer.current = null;
          setDragDelta(null);
        }}
        onPointerLeave={() => {
          clearHover();
          if (!routing.draft) setCursor(null);
        }}
      />
      {inspector}
      {draftActions}
      {reroute&&<LocalReroute target={reroute} doc={doc} style={props.routeStyle}
        select={props.onSelect} refresh={props.refresh} notify={props.onNotice}
        close={()=>{setReroute(undefined);canvas.current?.focus()}}/>}
      {showFilter&&<PickPanel settings={filter} change={setFilter} close={()=>setShowFilter(false)}
        layers={boardLayers(doc).map(v=>typeof v==='string'?v:v.name)}
        objects={doc.data.objects.filter(o=>!objectIsHidden(o,hidden,doc))} pick={props.onSelect} review={doc.data.imported_kicad?undefined:props.onWidthReview}/>}
      {overlap&&<CandidatePicker {...overlap} close={()=>{setOverlap(null);canvas.current?.focus()}}
        pick={id=>{props.onSelect([id]);setOverlap(null);canvas.current?.focus()}}/>}
      {measure&&<output className="precision-readout">
        ΔX {lengthText(measure[1].x-measure[0].x)}　ΔY {lengthText(measure[1].y-measure[0].y)}　
        <b>{routeText(Math.hypot(measure[1].x-measure[0].x,measure[1].y-measure[0].y))} {unit}</b>
      </output>}
      {!!dragRequest &&<output className="precision-readout">
        ΔX {lengthText(dragRequest.dx)}　ΔY {lengthText(dragRequest.dy)} {unit}
        {dragPreview?.applied_delta&&<b> → {lengthText(dragPreview.applied_delta.dx)}, {lengthText(dragPreview.applied_delta.dy)} {unit}</b>}
      </output>}
      {blocked&&!dragRequest&&<div className="blocked-drag">
        <b>{blocked.result.diagnostics[0]?.code==='DRAG_UNAVAILABLE'?t('会话不兼容','Incompatible session'):t('推挤受阻','Shove blocked')}</b>
        <span>{blocked.result.diagnostics[0]?.message}</span>
        <small>ΔX {lengthText(blocked.input.dx)}　ΔY {lengthText(blocked.input.dy)} {unit} · {t('原几何未变','Geometry unchanged')}</small>
        {blocked.result.diagnostics[0]?.code!=='DRAG_UNAVAILABLE'&&rerouteTarget&&blocked.input.ids.length===1&&blocked.input.ids[0]===rerouteTarget.id&&
          <button className="primary" onClick={()=>replaceTrack(rerouteTarget,blocked.input.dx,blocked.input.dy)}>
            {t('局部重布预检','Preview local reroute')}</button>}
        <div>
          {props.onOpenRules&&!doc.data.imported_kicad&&<button onClick={props.onOpenRules}>{t('查看规则','Rules')}</button>}
          {blocked.result.diagnostics[0]?.code!=='DRAG_UNAVAILABLE'&&props.onRouteTool&&
           <button onClick={()=>{props.onRouteMode('walkaround');props.onRouteTool?.();setBlocked(null)}}>{t('绕障布线','Route around')}</button>}
          <button onClick={()=>setBlocked(null)}>{t('关闭','Close')}</button>
        </div>
      </div>}
      {routing.draft && routePreview && !routePreview.routed && <output className="route-error" role="status">{failureText(routePreview)}</output>}
      {dragPreview && !dragPreview.routed && <output className="route-error" role="status">{dragPreview.diagnostics[0]?.message || t('此处无法推挤走线','Cannot shove traces here')}</output>}
      {dragPreview?.limited && <output className="route-error drag-limit" role="status">{dragPreview.diagnostics[0]?.message}{t('，已停在可用位置','. Stopped at the last valid position')}</output>}
      {hoverNet && <output className="canvas-caption net-readout">{t('网络','Net')} {hoverNet}</output>}
      {!routing.draft&&<div className="canvas-caption">
        {dragCaption ?? (doc.read_only
          ? t('只读','Read only')
          : tool === 'move_footprint'
            ? t('拖动封装或焊盘','Drag a footprint or pad')
            : tool === 'edit_track'
              ? t('拖动线段移动走线，拖动控制点改变形状','Drag a trace to move it, or drag a handle to reshape it')
              : tool === 'select'
                ? t('选择对象','Select an object')
                : tool === 'pan'
                  ? t('平移视图','Pan the view')
                  : tool === 'measure'
                    ? start
                      ? t('选择测量终点','Choose the measurement endpoint')
                      : t('选择测量起点','Choose the measurement start')
                    : tool === 'track'
                      ? routing.draft ? t('点击拐点 · V 换层 · Enter 完成 · Backspace 退一步 · Esc 取消','Click for a bend · V for via · Enter to finish · Backspace to step back · Esc to cancel') : t('点击焊盘或走线开始布线','Click a pad or trace to start routing')
                      : t(labels[tool]) + (start ? t(' · 点击终点','· Click the endpoint') : t(' · 点击画布放置','· Click to place')))}
      </div>}
      </div>
    </div>
  );
}
