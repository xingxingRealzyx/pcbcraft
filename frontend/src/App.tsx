import { displayCopper } from './stackup';
import Channels from './Channels';
import { Panelize } from './Panelize';
import { CompareRevisions } from './CompareRevisions';
import { StackupEditor } from './StackupEditor';
import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { openFile, saveFile, request, onWorkspaceChanged } from './bridge';
import { ComponentView } from './ComponentView';
import { LibraryView, type LibraryAction, type LibEvent } from './LibraryView';
import { ExchangeDialog } from './ExchangeDialog';
import { DbLibrary } from './DbLibrary';
import { ProposalPreview } from './ProposalPreview';
import { DesignTask } from './DesignTask';
import { SelectionDialog } from './SelectionDialog';
import { PadArray, PortTable } from './ObjectTools';
import { BoardOutputs } from './BoardOutputs';
import {
  BoardConnections,
  useBoardConnectivity,
  type Airwire,
  type ConnectivityReport,
} from './BoardConnections';
import { dragTracks, type DragResult, type TrackDrag } from './trackDrag';
import { copperLayer, type RouteLaunch, type RouteRequest, type RouteResult } from './routing';
import { diagnosticTarget, type DiagnosticFocus, type DiagnosticReport } from './diagnosticFocus';
import EditorCanvas from './EditorCanvas';
import { copyBoardView, forgetUnsavedBoardView, useBoardView } from './boardView';
import { useWorkspacePages } from './useWorkspacePages';
import { GridSettings, Home, Inspector, NewDialog, Sidebar, isLibrary, isModelDoc } from './Panels';
import { Dialog, Diagnostics, Icon, ToolButton } from './shared';
import {
  canMoveBoardObject,
  importedBoardTools,
  docIcon,
  labels,
  mm,
  moveObject,
  newKinds,
  objectName,
  toolsByKind,
  types,
  type Diagnostic,
  type Doc,
  type Facet,
  type Kind,
  type Obj,
  type Tool,
  type Workspace,
} from './model';
import PartsPicker from './PartsPicker';
import { PartBuilder } from './PartBuilder';
import { PartOrigins } from './PartOrigins';
import HistoryRecorder, { markHistoryEdit } from './HistoryRecorder';
import Engineering from './Engineering';
import {
  getSections,
  type Page as RulePage,
  loadDraft,
  migrateSavedDraft,
  storeDraft,
  RuleManager,
  CleanupDialog,
} from './RuleManager';
const BoardStudio = lazy(() => import('./BoardStudio'));
const SimulationPanel = lazy(() => import('./SimulationPanel'));
const CircuitSimulation = lazy(() => import('./CircuitSimulation'));
const ApplicationDesign = lazy(() => import('./ApplicationDesign'));

import { t } from './i18n';
import { usePreferences, lengthText, type Shortcut } from './preferences';
import { TaskGuide } from './TaskGuide';
import Settings, { type SettingsPage } from './Settings';
import { Recovery, useSnapshots } from './Recovery';
import {
  Search,
  TemplateDialog,
  ProjectPanel,
  ReviewRecord,
  type Check,
  type Command,
  type Menu,
} from './WorkspaceTools';
import type { Mode } from './Engineering';
import type { SimulationFocus } from './SimulationPanel';
import type { OutputPage } from './BoardOutputs';
import type { Placement } from './PartsPicker';

export default function App() {
  const pages = useWorkspacePages();
  const { prefs, update: updatePrefs, temporary } = usePreferences();
  const [placement, setPlacement] = useState<Placement>();
  const placing = useRef(false);
  const [powerNet, setPowerNet] = useState('');
  const [compact, setCompact] = useState(() => window.innerWidth < 1100);
  useEffect(() => {
    const media = matchMedia('(max-width: 1099px)');
    const change = () => setCompact(media.matches);
    media.addEventListener('change', change);
    return () => media.removeEventListener('change', change);
  }, []);
  const { workspace: ws, doc, refresh, externalOpen } = pages;
  const [checks, setChecks] = useState<
    Record<string, { queue: Check; previous?: Check; at: number; filter: string }>
  >({});
  const { queue, previous, at = 0, filter = '' } = checks[doc?.id ?? ''] ?? {};
  function recordCheck(next: Check, index = 0) {
    setChecks((all) => {
      const old = all[next.document_id];
      return {
        ...all,
        [next.document_id]: {
          queue: next,
          at: index,
          filter: old?.filter ?? '',
          previous: old?.queue.diagnostics === next.diagnostics ? old.previous : old?.queue,
        },
      };
    });
  }
  function updateReview(change: { at?: number; filter?: string }) {
    if (doc && queue) setChecks((all) => ({ ...all, [doc.id]: { ...all[doc.id], ...change } }));
  }
  const [origin, rememberView] = useState<{
    view: NonNullable<DiagnosticFocus['restore']>;
    selection: string[];
    hidden: Set<string>;
  }>();
  const [stickhub, setStickhub] = useState(false),
    [startup, setStartup] = useState(''),
    [notice, setNotice] = useState('就绪');
  const [menu, setMenu] = useState(''),
    [newKind, setNewKind] = useState<Kind | null>(null),
    [dialog, setDialog] = useState(''),
    [closeTarget, setCloseTarget] = useState<Doc | null>(null);
  const [tool, setTool] = useState<Tool>('select'),
    [selection, setSelection] = useState<string[]>([]),
    [fit, setFit] = useState(0),
    [zoom, setZoom] = useState({ seq: 0, delta: 1 });
  const [diagnosticFocus, setDiagnosticFocus] = useState<DiagnosticFocus | null>(null);
  const [checkedDocument, setCheckedDocument] = useState<{
    document_id: string;
    revision: number;
  } | null>(null);
  const focusSequence = useRef(0),
    checkSequence = useRef(0);
  const [routeLaunch, setRouteLaunch] = useState<RouteLaunch | null>(null);
  const connectivity = useBoardConnectivity(doc);
  const xReadout = useRef<HTMLElement>(null),
    yReadout = useRef<HTMLElement>(null);
  function setPos(p: { x: number; y: number }) {
    if (xReadout.current)
      xReadout.current.textContent = 'X ' + lengthText(Math.round(p.x / 1000) * 1000);
    if (yReadout.current)
      yReadout.current.textContent = 'Y ' + lengthText(Math.round(p.y / 1000) * 1000);
  }
  const [model, setModel] = useState(false),
    [facet, setFacet] = useState<Facet>('symbol'),
    [componentId, setComponentId] = useState<string | undefined>(),
    [libEvent, setLibEvent] = useState<LibEvent>({ seq: 0, action: 'sources' }),
    [issues, setIssues] = useState<Diagnostic[]>([]),
    [proposals, setProposals] = useState<any[]>([]),
    [context, setContext] = useState<{ x: number; y: number } | null>(null);
  const [showLeft, setShowLeft] = useState(true),
    [showRight, setShowRight] = useState(true),
    [tableFilter, setTableFilter] = useState('');
  const [dbEvent, setDbEvent] = useState<{
    seq: number;
    action: 'connect' | 'mapping' | 'browse';
  }>();
  useSnapshots(ws.documents, prefs, setNotice);
  useLayoutEffect(() => {
    setShowLeft(!compact && prefs.layout === 'design');
    setShowRight(prefs.layout !== 'focus');
  }, [prefs.layout, compact]);
  const messages = useRef<{ time: string; text: string }[]>([]);
  useEffect(() => {
    messages.current = [
      { time: new Date().toLocaleTimeString(), text: notice },
      ...messages.current,
    ].slice(0, 120);
  }, [notice]);
  type ClipboardReceipt = { clipboard_id: string; count: number; kind: Kind };
  const [clipboard, setClipboard] = useState<ClipboardReceipt | null>(null),
    menuBar = useRef<HTMLDivElement>(null);
  const boardView = useBoardView(doc);
  const {
    face,
    layer,
    hidden,
    routeStyle,
    routeMode,
    dragMode,
    grid,
    setImportedGrid,
    setDragMode,
    showAirwires,
    boardViewport,
    graphicsMode,
    setGraphicsMode,
    setFace,
    setLayer,
    toggleLayer,
    revealLayers,
    setRouteStyle,
    setRouteMode,
    setShowAirwires,
  } = boardView;
  const pendingFocus = useRef<{ doc: Doc; id: string; ids?: string[] } | null>(null);
  const selections = useRef(new Map<string, string[]>());
  useLayoutEffect(() => {
    if (!doc) return;
    return () => {
      selections.current.set(doc.id, selection);
    };
  }, [doc?.id, selection]);
  const currentDocId = useRef(doc?.id);
  currentDocId.current = doc?.id;
  const currentDocument = useRef(doc);
  currentDocument.current = doc;
  const objects = doc?.data.objects || [],
    editable = !!doc && !doc.read_only,
    editor = !!doc && !isLibrary(doc) && doc.kind !== 'dblib',
    picked = objects.filter((o) => selection.includes(o.id));
  const imported = !!doc?.data.imported_kicad;
  const documentTools = doc ? (imported ? importedBoardTools : toolsByKind[doc.kind]) : [];
  const movableSelection =
    picked.length > 0 && picked.every((o) => !o.locked && (!imported || canMoveBoardObject(o)));
  const trackSelection =
    picked.length > 0 && picked.every((o) => !o.locked && ['track', 'via'].includes(o.type));
  const instance =
    picked.length === 1 &&
    ['component', 'footprint'].includes(picked[0].type) &&
    (picked[0].model_key || picked[0].component_id)
      ? picked[0]
      : undefined;
  const modelAvailable = isModelDoc(doc) || !!instance;
  const refreshProposals = useCallback(async () => {
    const r = await request('agent.proposals');
    setProposals(r.proposals || []);
  }, []);
  useEffect(() => {
    let live = true,
      unlisten = () => {};
    const sync = (opened?: string) => {
      if (!live) return;
      (opened ? externalOpen(opened) : refresh()).then(
        () => {
          if (live) setStartup('');
        },
        (e) => {
          if (live) setStartup(String(e));
        },
      );
      refreshProposals().catch(() => {});
    };
    sync();
    request('system.info')
      .then((r) => {
        if (live) setStickhub(!!r.stickhub);
      })
      .catch(() => {});
    onWorkspaceChanged(sync)
      .then((off) => {
        if (live) unlisten = off;
        else off();
      })
      .catch(() => {});
    return () => {
      live = false;
      unlisten();
    };
  }, [refresh, externalOpen, refreshProposals]);
  useLayoutEffect(() => {
    const remember = doc && selections.current.get(doc.id);
    setSelection(remember?.filter((id) => doc?.data.objects.some((o) => o.id === id)) || []);
    setDiagnosticFocus(null);
    rememberView(undefined);
    setPlacement(undefined);
    setRouteLaunch(null);
    setModel(false);
    setComponentId(undefined);
    setTool('select');
    setPos({ x: 0, y: 0 });
    setLibEvent({ seq: 0, action: 'sources' });
    setDbEvent(undefined);
    setContext(null);
  }, [doc?.id, doc?.data.asset_id]);
  useEffect(() => {
    function outside(e: PointerEvent) {
      if (!menuBar.current?.contains(e.target as Node)) setMenu('');
      if (!(e.target as HTMLElement).closest('.context-menu')) setContext(null);
    }
    document.addEventListener('pointerdown', outside);
    return () => document.removeEventListener('pointerdown', outside);
  }, []);
  async function guard<T>(fn: () => Promise<T>): Promise<T | undefined> {
    try {
      return await fn();
    } catch (e) {
      setNotice(String(e));
      return undefined;
    }
  }
  const pendingWrites = useRef(new Map<string, Promise<Workspace>>());
  async function mutate(method: string, p: Record<string, unknown> = {}, d = doc) {
    if (!d) return;
    // Clicking Save can blur an inspector field and commit it first. Serialize
    // those writes against the revision acknowledged for this specific document.
    const prior = pendingWrites.current.get(d.id);
    const operation = (async () => {
      const previous = await prior;
      const before = previous?.documents.find((item) => item.id === d.id) ?? d;
      const revision = before.revision;
      const w = await request<Workspace>(method, {
        document_id: d.id,
        expected_revision: revision,
        ...p,
      });
      if (method === 'document.save' || method === 'document.save_as') {
        const saved = w.documents.find((item) => item.id === d.id);
        if (saved) {
          copyBoardView(before, saved);
          migrateSavedDraft(before, saved);
        }
      }
      const changed = w.documents.find((item) => item.id === d.id);
      if (changed && changed.revision > revision) markHistoryEdit(d.id, changed.revision, method);
      pages.receive(w);
      return w;
    })();
    pendingWrites.current.set(d.id, operation);
    try {
      return await operation;
    } finally {
      if (pendingWrites.current.get(d.id) === operation) pendingWrites.current.delete(d.id);
    }
  }
  function jump(target: string) {
    setMenu('');
    setContext(null);
    if (target === 'validate') {
      void validate();
      return;
    }
    if (target === 'template') {
      setNewKind(null);
    }
    if (target === 'widthSource' || target === 'filter') {
      setDialog('');
      changeTool(target === 'widthSource' ? 'track' : 'select');
      if (target === 'widthSource') setShowRight(true);
      requestAnimationFrame(() =>
        window.dispatchEvent(new Event(target === 'filter' ? 'pcbcraft:filter' : 'pcbcraft:width')),
      );
      return;
    }
    setDialog(target);
  }
  function focusObjects(ids: string[]) {
    setModel(false);
    setDialog('');
    setTool('select');
    setSelection(ids);
    if (!doc || !ids.length) return;
    const target = diagnosticTarget(doc, { code: '', message: '', object_ids: ids });
    if (!target) return;
    revealLayers(target.layers);
    setDiagnosticFocus({
      ...target,
      document_id: doc.id,
      revision: doc.revision,
      seq: ++focusSequence.current,
    });
  }
  function openTarget(target: { doc: Doc; id: string }) {
    setDialog('');
    if (doc?.id === target.doc.id) {
      focusObjects(target.id ? [target.id] : []);
      return;
    }
    pendingFocus.current = target;
    void activate(target.doc);
  }
  useLayoutEffect(() => {
    const target = pendingFocus.current;
    if (!doc || !target || target.doc.id !== doc.id) return;
    pendingFocus.current = null;
    if (target.id) focusObjects(target.ids ?? [target.id]);
  }, [doc?.id]);
  async function activate(d: Doc) {
    await guard(() => pages.activate(d.id));
  }
  const openDocument = (path: string) => pages.open(() => request('document.open', { path }));
  async function open() {
    await guard(async () => {
      const path = await openFile('打开设计文档或 KiCad 板');
      if (path) await openDocument(path);
    });
  }
  async function example(s: string) {
    await guard(async () => {
      setNotice('正在打开示例…');
      await pages.open(() => request('example.open', { example: s }));
      setNotice('已打开示例工程');
    });
  }
  async function save(as = false, d = doc) {
    if (!d || d.read_only) return false;
    return await guard(async () => {
      const pending = await pendingWrites.current.get(d.id);
      const current = pending?.documents.find((item) => item.id === d.id) ?? d;
      const suggested =
        as && d.data.imported_kicad && d.path?.toLowerCase().endsWith('.kicad_pcb')
          ? d.path.replace(/\.kicad_pcb$/i, '-edited.kicad_pcb')
          : d.name;
      const path = as || !d.path ? await saveFile(suggested) : d.path;
      if (!path) return false;
      const w = await mutate(
        as ? 'document.save_as' : 'document.save',
        { path, overwrite: true },
        current,
      );
      const saved = w?.documents.find((item) => item.id === d.id);
      setNotice(t('已保存 ') + (saved?.path || path).split(/[\\/]/).pop());
      return saved;
    });
  }
  async function close(d: Doc, discard = false) {
    if ((d.dirty || (d.kind === 'pcb' && loadDraft(d))) && !discard) {
      setCloseTarget(d);
      return;
    }
    await guard(async () => {
      await pages.close(() =>
        request('document.close', {
          id: d.id,
          document_id: d.id,
          expected_revision: d.revision,
          discard,
        }),
      );
      if (d.kind === 'pcb') storeDraft(d);
      forgetUnsavedBoardView(d);
      selections.current.delete(d.id);
      setChecks((all) => {
        const next = { ...all };
        delete next[d.id];
        return next;
      });
      setCloseTarget(null);
    });
  }
  function changeTool(t: Tool) {
    setPlacement(undefined);
    if (doc?.kind === 'sch' && t === 'component') {
      setTool('select');
      jump('parts');
      return;
    }
    if (t === 'track') setShowRight(true);
    if (doc?.kind === 'pcb' && t === 'track' && !copperLayer(layer).endsWith('.Cu')) {
      setLayer(imported ? (face === 'front' ? 'F.Cu' : 'B.Cu') : doc ? displayCopper(doc.data)[0] : 'Top Layer');
    }
    setTool(t);
    setModel(false);
    setNotice(labels[t] || t);
  }
  function library(action: LibraryAction) {
    setModel(false);
    setLibEvent((e) => ({ seq: e.seq + 1, action, documentId: doc?.id }));
  }
  function showModel(f: Facet = 'symbol', id?: string) {
    setFacet(f);
    setComponentId(id);
    setLibEvent({ seq: 0, action: 'sources' });
    setModel(true);
  }
  async function validate() {
    if (!doc) return;
    if (isLibrary(doc)) {
      library('check');
      return;
    }
    const sequence = ++checkSequence.current;
    await guard(async () => {
      const r = await request<DiagnosticReport>('document.validate', { document_id: doc.id });
      if (currentDocId.current !== doc.id || sequence !== checkSequence.current) return;
      recordCheck({ ...r, diagnostics: r.diagnostics || [] });
      setIssues(r.diagnostics || []);
      setCheckedDocument({ document_id: r.document_id, revision: r.revision });
      setDialog('check');
    });
  }
  function locateDiagnostic(
    diagnostic: Diagnostic,
    report: { document_id: string; revision: number; diagnostics?: Diagnostic[] },
  ) {
    const current = currentDocument.current;
    if (!current || current.id !== report.document_id || current.revision !== report.revision) {
      setNotice('文档已修改或切换，请重新检查。');
      return;
    }
    const target = diagnosticTarget(current, diagnostic);
    if (!target) return;
    if (report.diagnostics?.includes(diagnostic)) {
      const next = report as Check;
      recordCheck(next, report.diagnostics.indexOf(diagnostic));
    } else if (queue && queue.diagnostics.includes(diagnostic))
      updateReview({ at: queue.diagnostics.indexOf(diagnostic) });
    const view = boardViewport?.current();
    if (view && !origin) rememberView({ view, selection, hidden });
    revealLayers(target.layers);
    setSelection(target.ids);
    setDiagnosticFocus({
      ...target,
      document_id: report.document_id,
      revision: report.revision,
      seq: ++focusSequence.current,
    });
    setTool('select');
    setModel(false);
    setDialog('');
    setNotice(t('已定位：') + diagnostic.message);
  }
  function restoreView() {
    if (!origin || !doc) return;
    const selectionSet = new Set(origin.selection);
    setSelection(doc.data.objects.filter((o) => selectionSet.has(o.id)).map((o) => o.id));
    for (const name of origin.hidden) if (!hidden.has(name)) toggleLayer(name);
    setDiagnosticFocus({
      ids: [],
      locations: [],
      layers: [],
      bounds: [0, 0, 0, 0],
      restore: origin.view,
      document_id: doc.id,
      revision: doc.revision,
      seq: ++focusSequence.current,
    });
    rememberView(undefined);
  }
  const activeQueue = doc && queue?.document_id === doc.id ? queue : undefined;
  function stepIssue(delta: number) {
    if (!activeQueue?.diagnostics.length || !doc) return;
    for (let step = 1; step <= activeQueue.diagnostics.length; step++) {
      const index =
        (at + step * delta + activeQueue.diagnostics.length) % activeQueue.diagnostics.length;
      const next = activeQueue.diagnostics[index];
      if (filter && !(next.code + ' ' + next.message).toLowerCase().includes(filter.toLowerCase()))
        continue;
      if (diagnosticTarget(doc, next)) {
        locateDiagnostic(next, activeQueue);
        break;
      }
    }
  }
  const checkIsStale =
    !doc || checkedDocument?.document_id !== doc.id || checkedDocument.revision !== doc.revision;
  function locateConnection(wire: Airwire, report: ConnectivityReport, startRoute = false) {
    if (!doc || report.document_id !== doc.id || report.revision !== doc.revision) return;
    locateDiagnostic({ ...wire, code: 'UNCONNECTED', message: wire.net + ' 待连接' }, report);
    if (startRoute) {
      const candidate =
        wire.from.layer ||
        wire.layers.find((l) => copperLayer(l) === copperLayer(layer)) ||
        wire.layers[0] ||
        layer;
      const startingLayer = displayCopper(doc.data).find(l => copperLayer(l) === copperLayer(candidate)) || layer;
      setRouteLaunch({
        document_id: doc.id,
        revision: doc.revision,
        seq: ++focusSequence.current,
        start: { x: wire.from.x, y: wire.from.y },
        layer: startingLayer,
        net: wire.net,
      });
      setTool('track');
    }
  }
  function update(changes: Record<string, unknown>) {
    if (editable && selection.length)
      guard(() =>
        mutate('object.update_many', { updates: selection.map((id) => ({ id, changes })) }),
      );
  }
  function remove() {
    if (editable && picked.length && (!imported || trackSelection))
      guard(async () => {
        await mutate('object.remove_many', { ids: picked.map((o) => o.id) });
        setSelection([]);
      });
  }
  async function copy() {
    if (!doc || !picked.length || imported) return;
    await guard(async () => {
      const receipt = await request<ClipboardReceipt>('document.clipboard_copy', {
        document_id: doc.id,
        expected_revision: doc.revision,
        ids: picked.map((o) => o.id),
      });
      setClipboard(receipt);
      setNotice(t('已复制 ') + receipt.count + t(' 个对象'));
    });
  }
  async function paste() {
    if (!doc || imported || !editCheck() || !clipboard || clipboard.kind !== doc.kind) return;
    await guard(async () => {
      const result = await request<{ document_id: string; count: number; root_ids: string[] }>(
        'document.clipboard_paste',
        {
          document_id: doc.id,
          expected_revision: doc.revision,
          clipboard_id: clipboard.clipboard_id,
        },
      );
      await refresh();
      if (currentDocId.current === result.document_id) setSelection(result.root_ids);
      setNotice(t('已粘贴 ') + result.count + t(' 个对象'));
    });
  }
  function editCheck() {
    return !!doc && !doc.read_only && !isLibrary(doc) && doc.kind !== 'dblib';
  }
  function rotate() {
    if (!editCheck() || !movableSelection) return;
    guard(() =>
      mutate('object.update_many', {
        updates: picked.map((o) => ({
          id: o.id,
          changes:
            o.x2 !== undefined && o.y2 !== undefined
              ? {
                  x2: o.x - (o.y2 - o.y),
                  y2: o.y + (o.x2 - o.x),
                  ...(o.mid_x !== undefined && o.mid_y !== undefined
                    ? { mid_x: o.x - (o.mid_y - o.y), mid_y: o.y + (o.mid_x - o.x) }
                    : {}),
                }
              : { rotation: ((o.rotation || 0) + 90) % 360 },
        })),
      }),
    );
  }
  function layout(axis: 'x' | 'y', even = false) {
    const movable = picked
      .filter((o) => !o.parent || !selection.includes(String(o.parent)))
      .sort((a, b) => a[axis] - b[axis]);
    if (movable.length < (even ? 3 : 2)) return;
    const first = movable[0][axis],
      last = movable[movable.length - 1][axis],
      anchor = picked[0][axis];
    guard(() =>
      mutate('object.update_many', {
        updates: movable.map((o, i) => {
          const delta =
            (even ? Math.round(first + ((last - first) * i) / (movable.length - 1)) : anchor) -
            o[axis];
          return {
            id: o.id,
            changes: moveObject(o, axis === 'x' ? delta : 0, axis === 'y' ? delta : 0),
          };
        }),
      }),
    );
  }
  function selectAll() {
    setSelection(objects.map((o) => o.id));
    setModel(false);
  }
  const c = (
    label: string,
    icon: string,
    action: () => void,
    disabled = false,
    key?: string,
  ): Command => ({ label, icon, action, disabled, key });
  const file: Menu = {
    title: '文件',
    groups: [
      [
        c('新建文档…', 'ui/file-plus-2', () => setNewKind('sch'), false, '⌘N'),
        c('工程模板…', 'ui/files', () => jump('template')),
        c('图纸与模块…', 'ui/link-2', () => jump('project')),
        ...newKinds.map((k) =>
          c(t('新建', 'New ') + t(types[k].title), docIcon(k), () => setNewKind(k)),
        ),
      ],
      [c('新建数据库库…', 'ui/database', () => setNewKind('dblib'))],
      [
        c('打开文件…', 'ui/folder-open', open, false, '⌘O'),
        c('打开 KiCad 板…', 'eda/pcb-doc', open),
      ],
      [
        c('保存', 'ui/save', () => save(), !editable, '⌘S'),
        c('另存为…', 'ui/file-input', () => save(true), !editable, '⇧⌘S'),
        c('关闭文档', 'ui/file-x-2', () => doc && close(doc), !doc),
      ],
    ],
  };
  const edit: Menu = {
    title: '编辑',
    groups: [
      [
        c(
          '撤销',
          'ui/undo-2',
          () => guard(() => mutate('document.undo')),
          !editable || !doc?.can_undo,
          '⌘Z',
        ),
        c(
          '重做',
          'ui/redo-2',
          () => guard(() => mutate('document.redo')),
          !editable || !doc?.can_redo,
          '⇧⌘Z',
        ),
      ],
      [
        c('复制', 'ui/files', copy, imported || !picked.length, '⌘C'),
        c(
          '粘贴',
          'ui/file-input',
          paste,
          imported || !editCheck() || !clipboard || clipboard.kind !== doc?.kind,
          '⌘V',
        ),
        c(
          '删除',
          'ui/file-x-2',
          remove,
          !editable || !picked.length || (imported && !trackSelection),
          '⌫',
        ),
        c('旋转 90°', 'ui/redo-2', rotate, !editable || !movableSelection, 'R'),
        c('全选', 'ui/scan', selectAll, !editor, '⌘A'),
      ],
    ],
  };
  if (editor)
    edit.groups.push([
      c(
        '锁定选中对象',
        'ui/box',
        () =>
          guard(() =>
            mutate('object.update_many', {
              updates: picked
                .filter((o) => !o.locked)
                .map((o) => ({ id: o.id, changes: { locked: true } })),
            }),
          ),
        imported || !editable || !picked.some((o) => !o.locked),
      ),
      c(
        '解锁选中对象',
        'ui/box',
        () => {
          guard(() =>
            mutate('object.update_many', {
              updates: picked
                .filter((o) => o.locked)
                .map((o) => ({ id: o.id, changes: { locked: false } })),
            }),
          );
        },
        imported || !editable || !picked.some((o) => o.locked),
      ),
      c(
        '水平对齐',
        'ui/columns-2',
        () => layout('y'),
        !editable || picked.length < 2 || !movableSelection,
      ),
      c(
        '垂直对齐',
        'ui/columns-2',
        () => layout('x'),
        !editable || picked.length < 2 || !movableSelection,
      ),
      c(
        '水平等距分布',
        'ui/grid-2x2',
        () => layout('x', true),
        !editable || picked.length < 3 || !movableSelection,
      ),
      c(
        '垂直等距分布',
        'ui/grid-2x2',
        () => layout('y', true),
        !editable || picked.length < 3 || !movableSelection,
      ),
      c(
        '选中同网络对象',
        'ui/git-branch',
        () => {
          const nets = new Set(picked.map((o) => o.net).filter(Boolean));
          setSelection(objects.filter((o) => o.net && nets.has(o.net)).map((o) => o.id));
        },
        !picked.some((o) => o.net),
      ),
      c(
        '批量设置网络…',
        'eda/net-label',
        () => setDialog('net'),
        (imported && !trackSelection) ||
          !editable ||
          !picked.some((o) =>
            ['pad', 'track', 'via', 'wire', 'port', 'power', 'net_label'].includes(o.type),
          ) ||
          !movableSelection,
      ),
      c(
        '批量更改图层…',
        'eda/layer-stack',
        () => setDialog('layer'),
        (imported && !trackSelection) ||
          !editable ||
          !picked.some((o) => o.layer) ||
          !movableSelection,
      ),
    ]);
  const view: Menu = {
    title: '视图',
    groups: [
      [
        c('适合窗口', 'ui/scan', () => setFit((f) => f + 1), !editor, prefs.keys.fit.toUpperCase()),
        c('放大', 'ui/zoom-in', () => setZoom((z) => ({ seq: z.seq + 1, delta: 1.35 })), !editor),
        c('缩小', 'ui/search', () => setZoom((z) => ({ seq: z.seq + 1, delta: 0.74 })), !editor),
        c('平移', 'ui/move', () => changeTool('pan'), !editor),
      ],
      [
        c(showLeft ? t('收起工作区') : t('显示工作区'), 'ui/panel-left', () =>
          setShowLeft(!showLeft),
        ),
        c(
          showRight ? t('收起检查器') : t('显示检查器'),
          'ui/columns-2',
          () => setShowRight(!showRight),
          !doc,
        ),
        c('文档工作台', 'ui/panels-top-left', pages.home),
      ],
    ],
  };
  const place = documentTools.map((t) =>
    c(
      t.label,
      t.icon,
      () => changeTool(t.mode),
      !editable,
      t.mode === 'track' ? prefs.keys.route.toUpperCase() : undefined,
    ),
  );
  const libCommands: Command[] =
    doc?.kind === 'intlib'
      ? [
          c('浏览器件', 'ui/component', () => library('components')),
          c('提取源文件', 'eda/extract-sources', () => library('extract')),
        ]
      : [
          c('添加符号库', 'eda/add-symbol', () => library('symbols')),
          c('添加封装库', 'eda/add-footprint', () => library('footprints')),
          c('引脚映射', 'eda/pin-map', () => library('map')),
          c('检查工程', 'eda/validate', () => library('check')),
          c('编译集成库', 'eda/compile', () => library('compile')),
        ];
  const assetTools: Command[] =
    doc?.kind === 'schlib'
      ? [c('引脚管理器…', 'eda/pin-table', () => setDialog('ports'))]
      : doc?.kind === 'pcblib'
        ? [
            c('焊盘阵列…', 'eda/pad-array', () => setDialog('array'), !editable),
            c('焊盘管理器…', 'eda/pin-map', () => setDialog('ports')),
          ]
        : [];
  const dbCommands: Command[] = [
    c('连接 SQLite…', 'ui/database', () =>
      setDbEvent((e) => ({ seq: (e?.seq || 0) + 1, action: 'connect' })),
    ),
    c('字段映射', 'ui/columns-2', () =>
      setDbEvent((e) => ({ seq: (e?.seq || 0) + 1, action: 'mapping' })),
    ),
    c('浏览器件', 'ui/table-2', () =>
      setDbEvent((e) => ({ seq: (e?.seq || 0) + 1, action: 'browse' })),
    ),
  ];
  const design: Menu = {
    title: doc?.kind === 'dblib' ? t('数据库') : isLibrary(doc) ? '工程' : t('设计'),
    groups: [
      doc?.kind === 'dblib'
        ? dbCommands
        : isLibrary(doc)
          ? libCommands
          : [
              ...assetTools,
              c('检查文档', 'eda/validate', validate, !doc),
              c(
                '对象表格',
                'ui/table-2',
                () => {
                  setTableFilter('');
                  setDialog('table');
                },
                !editor,
              ),
              c('栅格设置…', 'ui/grid-2x2', () => setDialog('grid'), !editor || !editable),
              ...(!imported && (doc?.kind === 'pcb' || doc?.kind === 'sch')
                ? [c(t('应用设计…', 'Application design…'), 'ui/boxes', () => setDialog('application'))]
                : []),
              ...(doc?.kind === 'pcb'
                ? [
                    c(
                      t('布线角度 · ') + (routeStyle === '45' ? '45°' : t('直角')),
                      'eda/route',
                      () => setRouteStyle(routeStyle === '45' ? 'orthogonal' : '45'),
                      !editable,
                    ),
                    c('整板 3D 与渲染…', 'eda/body-3d', () => setDialog('3d')),
                    c(
                      '板框、覆铜与布线…',
                      'eda/route',
                      () => setDialog('engineering'),
                      !editable || imported,
                    ),
                    c(t('叠层管理…','Layer stack…'), 'ui/list-tree', () => setDialog('stackup')),
                    c('设计规则…', 'eda/drc', () => setDialog('rules'), !editable || imported),
                    c(t('AI 设计任务…', 'AI design task…'), 'ui/workflow', () => jump('design-task'), !editable || imported),
                    c(
                      '线宽来源',
                      'ui/sliders-horizontal',
                      () => jump('widthSource'),
                      !editable,
                      prefs.keys.width.toUpperCase(),
                    ),
                    c('线宽连续性与缩颈…', 'ui/route', () => jump('widths'), !editable || imported),
                    c('线宽复核…', 'ui/git-compare', () => jump('widthReview'), imported),
                    c(
                      '布线清理…',
                      'ui/waypoints',
                      () => setDialog('cleanup'),
                      !editable || imported,
                    ),
                    c('信号、电源与热仿真…', 'ui/zap', () => setDialog('simulation'), imported),
                    c('未连接网络…', 'ui/git-branch', () => setDialog('connections')),
                    c(showAirwires ? t('隐藏飞线') : t('显示飞线'), 'ui/git-branch', () =>
                      setShowAirwires(!showAirwires),
                    ),
                    c(t('拼板与制造图…', 'Panel and drawing…'), 'eda/output', () => setDialog('panelize'), imported),
                    c('制造输出与规则检查…', 'eda/output', () => setDialog('outputs')),
                  ]
                : []),
              ...(doc?.kind === 'sch'
                ? [
                    c('原生器件库…', 'eda/place-component', () => setDialog('parts'), !editable),
                    c(t('层次与变体…', 'Channels and variants…'), 'ui/workflow', () => setDialog('channels'), !editable || imported),
                    c('电气规则检查…', 'eda/drc', () => setDialog('erc')),
                    c(t('原理图电路仿真…', 'Schematic simulation…'), 'ui/zap', () => jump('simulation'), imported),
                    c(
                      '从集成库放置器件…',
                      'eda/place-component',
                      () => setDialog('parts'),
                      !editable,
                    ),
                    c('提取网络表…', 'ui/git-branch', () => setDialog('netlist')),
                    c('更新至 PCB…', 'eda/pcb-doc', () => setDialog('pcb')),
                    c('物料清单…', 'ui/table-2', () => setDialog('bom')),
                    c('原理图输出…', 'eda/output', () => setDialog('export')),
                  ]
                : []),
              ...(!imported && (doc?.kind === 'pcb' || doc?.kind === 'sch')
                ? [
                    c(t('器件来源…', 'Part sources…'), 'ui/list-checks', () => jump('part-origins')),
                    c(t('版本对比…', 'Compare revisions…'), 'ui/git-compare', () => setDialog('compare')),
                  ]
                : []),
              ...(modelAvailable ? [c('器件模型', 'ui/component', () => showModel())] : []),
            ],
    ],
  };
  const tools: Menu = {
    title: '工具',
    groups: [
      [
        c(
          '测量距离',
          'ui/ruler',
          () => changeTool('measure'),
          !editor,
          prefs.keys.measure.toUpperCase(),
        ),
        c(
          '命令目录…',
          'ui/search',
          () => {
            setDialog('commands');
          },
          false,
          '⇧⌘P',
        ),
        c(t('制作候选库…', 'Build candidate library…'), 'eda/compile', () => jump('parts-build')),
        c('设置中心…', 'ui/settings-2', () => jump('settings')),
        c('恢复中心…', 'ui/clock-3', () => jump('recovery')),
        c('检查队列与复核…', 'ui/list-checks', () => jump('review'), !activeQueue),
        c('操作消息…', 'ui/message-square-text', () => setDialog('messages')),
        c(
          '设计过程与回放…',
          'ui/workflow',
          () => setDialog('history'),
          !doc || !['sch', 'pcb'].includes(doc.kind),
        ),
        c('Agent 编辑提案…', 'ui/workflow', () => setDialog('proposals')),
      ],
    ],
  };
  const menus: Menu[] = [
    file,
    edit,
    view,
    ...(place.length ? [{ title: '放置', groups: [place] }] : []),
    design,
    tools,
    {
      title: '窗口',
      groups: [
        [
          c('文档工作台', 'ui/panels-top-left', pages.home),
          ...ws.documents.map((d) => c(d.name, docIcon(d.kind), () => activate(d))),
        ],
      ],
    },
    {
      title: '帮助',
      groups: [
        [
          c(t('工作台指南', 'Workbench guide') + '…', 'ui/workflow', () => jump('guide')),
          c('打开 TimingParts 示例', 'eda/pkg-doc', () => example('ne555')),
          ...(stickhub ? [c('打开 StickHub 示例', 'eda/pcb-doc', () => example('stickhub'))] : []),
          c('关于 PCBCraft', 'ui/circuit-board', () => setDialog('about')),
        ],
      ],
    },
  ];
  function act(cmd: Command) {
    if (cmd.disabled) return;
    setMenu('');
    setContext(null);
    cmd.action();
  }
  useEffect(() => {
    function key(e: KeyboardEvent) {
      const typing = (e.target as HTMLElement).closest('input,textarea,select,[contenteditable]');
      if (e.defaultPrevented || e.isComposing) return;
      if (e.key === 'Escape') {
        setMenu('');
        setContext(null);
        if (!typing && !document.querySelector('dialog[open]')) {
          setTool('select');
          setPlacement(undefined);
        }
        return;
      }
      if (typing || document.querySelector('dialog[open]')) return;
      const k = e.key.toLowerCase(),
        mod = e.metaKey || e.ctrlKey;
      let action: (() => void) | undefined;
      if (mod) {
        if (k === ',') action = () => jump('settings');
        if (k === 's') action = () => save(e.shiftKey);
        if (k === 'o') action = open;
        if (k === 'n') action = () => setNewKind('sch');
        if (k === 'z')
          action = () => guard(() => mutate(e.shiftKey ? 'document.redo' : 'document.undo'));
        if (k === 'y') action = () => guard(() => mutate('document.redo'));
        if (k === 'c' && picked.length) action = copy;
        if (k === 'v') action = paste;
        if (k === 'a' && editor) action = selectAll;
        if (k === 'p' && e.shiftKey) action = () => setDialog('commands');
      } else if (editor) {
        if (k === 'delete' || k === 'backspace') action = remove;
        if (k === 'r') action = rotate;
        if (!e.shiftKey && !e.altKey) {
          const name = (Object.keys(prefs.keys) as Shortcut[]).find((id) => prefs.keys[id] === k);
          if (name === 'fit') action = () => setFit((f) => f + 1);
          if (name === 'select') action = () => changeTool('select');
          if (name === 'measure') action = () => changeTool('measure');
          if (doc?.kind === 'pcb') {
            if (name === 'route' && editable) action = () => changeTool('track');
            if (name === 'width' && editable) action = () => jump('widthSource');
            if (name === 'filter') action = () => jump('filter');
          }
          if (k === '[' || k === ']') action = () => stepIssue(k === ']' ? 1 : -1);
        }
      }
      if (action) {
        e.preventDefault();
        action();
      }
    }
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  });
  async function placeObject(o: Partial<Obj>) {
    if (!doc) return false;
    if (o.type === 'component' && !placement) {
      jump('parts');
      return false;
    }
    if (o.type === 'component' && placement) {
      if (placing.current) return false;
      placing.current = true;
      try {
        const w = await request<Workspace>('parts.place', {
          ...placement,
          x: o.x,
          y: o.y,
          document_id: doc.id,
          expected_revision: doc.revision,
        });
        pages.receive(w);
        const match = placement.reference.match(/^(.*?)([0-9]+)$/);
        const prefix = match?.[1] || placement.reference;
        let n = BigInt(match?.[2] || 0) + 1n;
        const used = new Set(
          w.documents.find((v) => v.id === doc.id)?.data.objects.map((v) => v.name),
        );
        while (used.has(prefix + n)) n++;
        setPlacement((old) => (old === placement ? { ...placement, reference: prefix + n } : old));
        return true;
      } catch (e) {
        setNotice(String(e));
        return false;
      } finally {
        placing.current = false;
      }
    }
    try {
      await mutate('object.add', { object: o });
      return true;
    } catch (e) {
      setNotice(String(e));
      return false;
    }
  }
  async function commitRoute(route: RouteRequest) {
    if (!doc) return false;
    try {
      const result = await request<RouteResult>('board.route', {
        ...route,
        document_id: doc.id,
        expected_revision: doc.revision,
      });
      if (!result.routed) {
        if (currentDocId.current === doc.id)
          setNotice(result.diagnostics[0]?.message || '当前路径不可布线');
        return false;
      }
      if (result.committed) await refresh();
      if (currentDocId.current === doc.id)
        setNotice(
          result.committed
            ? `已完成布线 · ${result.segments.filter((o) => o.type === 'track').length} 段 · ${result.segments.filter((o) => o.type === 'via').length} 个过孔`
            : t('该连接已存在'),
        );
      return true;
    } catch (error) {
      setNotice(String(error));
      return false;
    }
  }
  async function commitDrag(gesture: TrackDrag, preview: DragResult) {
    await guard(async () => {
      if (!preview.routed) {
        setNotice(preview.diagnostics[0]?.message || '此处无法推挤走线');
        return;
      }
      if (preview.refill_zones) setNotice('正在重铺铜并检查间距…');
      const result = await dragTracks({ ...gesture, ...preview.applied_delta }, false);
      if (result.committed) await refresh();
      if (currentDocId.current === gesture.document_id) {
        const success = preview.limited
          ? '已移动到可用位置 · ' + preview.diagnostics[0].message
          : t('走线已移动');
        setNotice(result.routed ? success : result.diagnostics[0]?.message || '此处无法推挤走线');
      }
    });
  }
  const renderCommands = (commands: Command[]) =>
    commands.map((cmd, i) => (
      <button
        key={cmd.label + i}
        className="menu-item"
        aria-label={t(cmd.label)}
        disabled={cmd.disabled}
        onClick={() => act(cmd)}
      >
        <Icon name={cmd.icon} size={16} />
        <span>{t(cmd.label)}</span>
        <kbd>{cmd.key}</kbd>
      </button>
    ));
  const toolbar = (cmd: Command) => (
    <ToolButton
      key={cmd.label}
      label={cmd.label.replace(/…$/, '')}
      icon={cmd.icon}
      onClick={() => act(cmd)}
      disabled={cmd.disabled}
      shortcut={cmd.key}
    />
  );
  if (!pages.ready && !startup)
    return <div className="app" aria-label={t('正在恢复工作区')} aria-busy="true" />;
  return (
    <div
      className={'app ' + (!doc ? 'is-home ' : '') + (compact ? 'is-compact' : '')}
      data-document={doc?.kind}
    >
      <HistoryRecorder
        doc={doc}
        open={dialog === 'history'}
        onClose={() => setDialog('')}
        recovery={() => jump('recovery')}
      />
      <header className="menubar" ref={menuBar}>
        <button className="brand" onClick={pages.home} title={t('工程工作台', 'Workspace')}>
          <span>
            <Icon name="ui/circuit-board" size={21} />
          </span>
          <strong>PCBCraft</strong>
        </button>
        {menus.map((m) => (
          <div className="menu-wrap" key={m.title}>
            <button
              aria-haspopup="menu"
              aria-expanded={menu === m.title}
              className={menu === m.title ? 'open' : ''}
              onMouseEnter={() => {
                if (menu) setMenu(m.title);
              }}
              onClick={() => setMenu(menu === m.title ? '' : m.title)}
            >
              {t(m.title)}
            </button>
            {m.title === menu && (
              <div
                role="menu"
                className={
                  m === design && doc?.kind === 'pcb' ? 'dropdown design-commands' : 'dropdown'
                }
              >
                {m.groups.map((g, i) => (
                  <div className="menu-group" key={i}>
                    {renderCommands(g)}
                  </div>
                ))}
              </div>
            )}
          </div>
        ))}
        <div className="menu-spacer" />
        <nav className="task-tabs" aria-label={t('工作页', 'Workspaces')}>
          {(
            [
              ['sch', '原理图', 'eda/sch-doc'],
              ['pcb', 'PCB', 'eda/pcb-doc'],
              ['3d', '3D', 'ui/box'],
              ['rules', '规则', 'eda/drc'],
              ['simulation', '仿真', 'ui/zap'],
              ['outputs', '制造', 'eda/output'],
            ] as const
          ).map(([id, title, icon]) => {
            const editing = id === 'sch' || id === 'pcb';
            const related = ws.documents.filter((d) => d.kind === id);
            const target = related.find(
              (d) =>
                (d.data.source_sheet === doc?.data.design_id && !!doc?.data.design_id) ||
                (d.data.design_id === doc?.data.source_sheet && !!doc?.data.source_sheet),
            );
            const active = editing ? doc?.kind === id && !dialog : id === dialog;
            return (
              <button
                key={id}
                title={t(title)}
                aria-label={t(title)}
                aria-current={active ? 'page' : undefined}
                disabled={
                  !editing &&
                  (id === 'simulation'
                    ? imported || (doc?.kind !== 'pcb' && doc?.kind !== 'sch')
                    : doc?.kind !== 'pcb' || ((imported || doc.read_only) && id === 'rules'))
                }
                onClick={() => {
                  if (!editing) {
                    jump(id);
                    return;
                  }
                  if (doc?.kind === id) {
                    setModel(false);
                    return;
                  }
                  if (target || related.length === 1) {
                    void activate(target || related[0]);
                    return;
                  }
                  if (related.length > 1) jump('project');
                  else setNewKind(id);
                }}
              >
                <Icon name={icon} size={17} />
                <span>{t(title)}</span>
              </button>
            );
          })}
        </nav>
        <div className="menu-spacer" />
        <button
          className="command-key"
          aria-label={t('命令', 'Commands')}
          onClick={() => {
            setDialog('commands');
          }}
        >
          <Icon name="ui/search" size={14} />
          <span>{t('命令', 'Commands')}</span>
          <kbd>⇧⌘P</kbd>
        </button>
        <button
          className="icon-button"
          title={t('图纸与模块', 'Project')}
          onClick={() => jump('project')}
        >
          <Icon name="ui/folder-tree" />
        </button>
        <button
          className="icon-button"
          title={t('历史与恢复', 'History and recovery')}
          onClick={() => jump(doc && ['sch', 'pcb'].includes(doc.kind) ? 'history' : 'recovery')}
        >
          <Icon name="ui/clock-3" />
        </button>
        <button
          className="icon-button"
          title={t('设置中心', 'Settings')}
          onClick={() => jump('settings')}
        >
          <Icon name="ui/settings-2" size={20} />
        </button>
        {proposals.length > 0 && (
          <button className="pending" onClick={() => setDialog('proposals')}>
            {t('待审批')} {proposals.length}
          </button>
        )}
      </header>
      <nav className="document-tabs">
        <button className={!doc ? 'current' : ''} onClick={pages.home}>
          <Icon name="ui/panels-top-left" />
          {t('文档工作台')}
        </button>
        {ws.documents.map((d) => (
          <div className={'doc-tab ' + (d.id === doc?.id ? 'current' : '')} key={d.id}>
            <button onClick={() => activate(d)}>
              <Icon name={docIcon(d.kind)} />
              {d.name}
              {d.dirty && <i className="dirty" />}
            </button>
            <button className="tab-close" aria-label={t('关闭 ') + d.name} onClick={() => close(d)}>
              <Icon name="ui/x" size={11} />
            </button>
          </div>
        ))}
        <button className="new-tab" aria-label={t('新建文档')} onClick={() => setNewKind('sch')}>
          <Icon name="ui/plus" size={15} />
        </button>
      </nav>
      <div className="toolbar">
        <button
          className="icon-button"
          aria-pressed={showLeft}
          title={t('切换工作区', 'Toggle sidebar')}
          onClick={() => setShowLeft(!showLeft)}
        >
          <Icon name="ui/panel-left" />
        </button>
        <ToolButton icon="ui/file-plus-2" label="新建" onClick={() => setNewKind('sch')} />
        <ToolButton icon="ui/folder-open" label="打开" onClick={open} />
        {toolbar(file.groups[file.groups.length - 1][0])}
        <i />
        {toolbar(edit.groups[0][0])}
        {toolbar(edit.groups[0][1])}
        <i />
        {!doc ? (
          <>
            <ToolButton icon="ui/panels-top-left" label="文档工作台" active onClick={pages.home} />
            <ToolButton icon="ui/search" label="命令目录" onClick={() => setDialog('commands')} />
          </>
        ) : doc.kind === 'dblib' ? (
          dbCommands.map(toolbar)
        ) : isLibrary(doc) ? (
          libCommands.map(toolbar)
        ) : (
          <>
            <ToolButton
              icon="ui/mouse-pointer-2"
              label="选择"
              shortcut={prefs.keys.select.toUpperCase()}
              active={tool === 'select' && !model}
              onClick={() => changeTool('select')}
            />
            {documentTools.slice(0, doc.kind === 'pcb' ? 5 : 6).map((t) => (
              <ToolButton
                key={t.mode}
                icon={t.icon}
                label={t.label}
                shortcut={t.mode === 'track' ? prefs.keys.route.toUpperCase() : undefined}
                active={tool === t.mode && !model}
                disabled={!editable}
                onClick={() => changeTool(t.mode)}
              />
            ))}
            <i />
            {assetTools.map(toolbar)}
            {toolbar(view.groups[0][0])}
            <ToolButton
              icon="ui/ruler"
              label="测量"
              shortcut={prefs.keys.measure.toUpperCase()}
              active={tool === 'measure'}
              onClick={() => changeTool('measure')}
            />
            {modelAvailable && (
              <ToolButton
                icon="ui/component"
                label="器件模型"
                active={model}
                onClick={() => showModel()}
              />
            )}
          </>
        )}
        {doc?.kind === 'pcb' && (
          <>
            <i />
            <ToolButton
              icon="ui/sliders-horizontal"
              label="线宽来源"
              shortcut={prefs.keys.width.toUpperCase()}
              disabled={!editable}
              onClick={() => jump('widthSource')}
            />
            <ToolButton
              icon="ui/waypoints"
              label="自动布线"
              disabled={imported || !editable}
              onClick={() => jump('eng:autoroute')}
            />
            <ToolButton
              icon="ui/git-compare"
              label="线宽复核"
              disabled={imported}
              onClick={() => jump('widthReview')}
            />
            {!imported && (
              <button className="dt-launch" disabled={!editable} onClick={() => jump('design-task')}>
                <Icon name="ui/workflow" />
                {t('AI 设计任务', 'AI design task')}
              </button>
            )}
            <button className="primary" onClick={validate}>
              <Icon name="eda/drc" />
              {t('规则检查', 'Run DRC')}
            </button>
          </>
        )}
        {doc?.kind === 'sch' && (
          <>
            <ToolButton
              icon="ui/cpu"
              label="选件器"
              disabled={!editable}
              onClick={() => jump('parts')}
            />
            <ToolButton icon="ui/link-2" label="引脚联动" onClick={() => jump('project')} />
            <button className="primary" onClick={() => jump('pcb')}>
              {t('更新至 PCB', 'Update PCB')}
            </button>
          </>
        )}
        {doc && (
          <button
            className="icon-button toggle-inspector"
            aria-pressed={showRight}
            title={t('切换检查器', 'Toggle inspector')}
            onClick={() => setShowRight(!showRight)}
          >
            <Icon name="ui/columns-2" />
          </button>
        )}
      </div>
      <div className="workarea">
        {showLeft && (
          <Sidebar
            commands={() => setDialog('commands')}
            jump={jump}
            focusObjects={focusObjects}
            refresh={refresh}
            notify={setNotice}
            workspace={ws}
            doc={doc}
            home={pages.home}
            activate={activate}
            selection={selection}
            select={(ids) => {
              setSelection(ids);
              setModel(false);
            }}
            layer={layer}
            setLayer={(name) => {
              setLayer(name);
              if (hidden.has(name)) revealLayers([name]);
              if (doc?.kind === 'pcb' && tool === 'track' && !copperLayer(name).endsWith('.Cu'))
                setTool('select');
            }}
            hidden={hidden}
            toggleLayer={toggleLayer}
            viewModel={showModel}
            showCopper={boardView.showCopper}
            stackup={() => setDialog('stackup')}
            openNew={setNewKind}
          />
        )}
        <section className="center">
          {startup && (
            <div className="alert">
              <b>{t('无法连接桌面会话')}</b>
              <span>{startup}</span>
              <button
                onClick={() =>
                  refresh().then(
                    () => setStartup(''),
                    (e) => setStartup(String(e)),
                  )
                }
              >
                {t('重新连接')}
              </button>
            </div>
          )}
          {!doc ? (
            <Home
              documents={ws.documents}
              create={setNewKind}
              open={open}
              activate={activate}
              example={example}
              stickhub={stickhub}
              jump={jump}
            />
          ) : (
            <>
              <div className="canvas-header">
                <div>
                  <Icon name={docIcon(doc.kind)} size={15} />
                  <strong>{doc.name}</strong>
                  <span>{t(types[doc.kind].title)}</span>
                  {doc.read_only && <small title={doc.data.read_only_reason}>{t('只读')}</small>}
                </div>
                {!!doc.data.imported_kicad && (
                  <div className="mode-switch" role="group" aria-label={t('观察板面')}>
                    {(['front', 'back'] as const).map((side) => (
                      <button
                        key={side}
                        className={face === side ? 'chosen' : ''}
                        aria-pressed={face === side}
                        onClick={() => {
                          setFace(side);
                          setSelection([]);
                        }}
                      >
                        {side === 'front' ? t('顶面') : t('底面')}
                      </button>
                    ))}
                  </div>
                )}
                {modelAvailable && (
                  <div className="mode-switch">
                    <button className={!model ? 'chosen' : ''} onClick={() => setModel(false)}>
                      {isLibrary(doc) ? t('库工程') : t('编辑器')}
                    </button>
                    <button
                      className={model ? 'chosen' : ''}
                      onClick={() => showModel(facet, componentId)}
                    >
                      {t('器件模型')}
                    </button>
                  </div>
                )}
              </div>
              {doc.kind === 'dblib' ? (
                <DbLibrary
                  key={doc.id}
                  doc={doc}
                  action={dbEvent}
                  refresh={refresh}
                  notify={setNotice}
                />
              ) : model && modelAvailable ? (
                <ComponentView
                  key={JSON.stringify([
                    doc.id,
                    doc.data.asset_id,
                    componentId,
                    instance?.id,
                    facet,
                  ])}
                  doc={doc}
                  facet={facet}
                  setFacet={setFacet}
                  componentId={componentId}
                  instanceId={instance?.id}
                  refresh={refresh}
                  notify={setNotice}
                />
              ) : isLibrary(doc) ? (
                <LibraryView
                  key={doc.id}
                  doc={doc}
                  event={libEvent}
                  workspace={ws}
                  refresh={refresh}
                  openDocument={async (path) => {
                    if (currentDocId.current === doc.id) await openDocument(path);
                  }}
                  notify={setNotice}
                  viewModel={(id) => showModel('symbol', id)}
                />
              ) : (
                <EditorCanvas
                  refresh={refresh}
                  widthKey={prefs.keys.width}
                  key={doc.id}
                  onOpenRules={() => jump('widths')}
                  onWidthReview={() => jump('widthReview')}
                  onRouteTool={() => changeTool('track')}
                  boardViewport={boardViewport}
                  graphicsMode={graphicsMode}
                  onGraphicsMode={setGraphicsMode}
                  grid={grid}
                  onEdit={(id, changes) =>
                    guard(() => mutate('object.update_many', { updates: [{ id, changes }] }))
                  }
                  mirrored={!!doc.data.imported_kicad && face === 'back'}
                  routeStyle={routeStyle}
                  routeMode={routeMode}
                  dragMode={dragMode}
                  onDragMode={setDragMode}
                  onTrackDrag={commitDrag}
                  onRouteMode={setRouteMode}
                  onRouteStyle={setRouteStyle}
                  onRoute={commitRoute}
                  routeLaunch={routeLaunch}
                  onRouteLayer={(next) => {
                    setLayer(next);
                    revealLayers([next]);
                  }}
                  airwires={showAirwires ? connectivity.report?.airwires || [] : []}
                  unconnectedCount={connectivity.report?.unconnected_count}
                  onConnections={() => setDialog('connections')}
                  doc={doc}
                  tool={tool}
                  layer={layer}
                  hidden={hidden}
                  selection={selection}
                  diagnosticFocus={diagnosticFocus}
                  onSelect={(ids) => {
                    setDiagnosticFocus(null);
                    setSelection(ids);
                  }}
                  fitKey={fit}
                  zoomKey={zoom}
                  onPosition={setPos}
                  onNotice={setNotice}
                  onContext={setContext}
                  onPlace={placeObject}
                  onMove={(ids, dx, dy) =>
                    guard(async () => {
                      if (
                        !imported &&
                        ids.length === 1 &&
                        objects.some((o) => o.id === ids[0] && o.type === 'via')
                      ) {
                        const r = await request('board.move_via', {
                          document_id: doc.id,
                          expected_revision: doc.revision,
                          id: ids[0],
                          dx,
                          dy,
                        });
                        await refresh();
                        setNotice('过孔已移动，联动 ' + r.linked_tracks + ' 段走线');
                        return;
                      }
                      return mutate('object.update_many', {
                        updates: objects
                          .filter((o) => ids.includes(o.id))
                          .map((o) => ({ id: o.id, changes: moveObject(o, dx, dy) })),
                      });
                    })
                  }
                />
              )}
            </>
          )}
        </section>
        {doc && showRight && (
          <Inspector
            doc={doc}
            selection={selection}
            save={update}
            jump={jump}
            placement={placement}
            model={() => showModel()}
            openNew={setNewKind}
            proposals={proposals.length}
            showProposals={() => setDialog('proposals')}
            validate={validate}
            table={() => setDialog('table')}
          />
        )}
      </div>
      <footer className="status">
        <span className="ready-dot" />
        {doc && (
          <b>
            {doc.dirty ? t('未保存', 'Unsaved') : t('已保存', 'Saved')} · R{doc.revision}
          </b>
        )}
        {placement && (
          <strong>
            {placement.reference} · {placement.part_id} · Esc
          </strong>
        )}
        <button className="notice" title={t(notice)} onClick={() => setDialog('messages')}>
          {t(notice)}
        </button>
        <div className="status-space" />
        {doc && editor && (
          <>
            <code ref={xReadout}>X 0</code>
            <code ref={yReadout}>Y 0</code>
            <span>{prefs.unit}</span>
            <button onClick={() => setDialog('grid')} disabled={!editable}>
              {t('栅格', 'Grid')} {lengthText(grid)} {prefs.unit}
            </button>
          </>
        )}
        {origin && (
          <button onClick={restoreView}>
            <Icon name="ui/arrow-left" size={14} />
            {t('返回原视图', 'Return to view')}
          </button>
        )}
        {activeQueue && (
          <button className="queue-button" onClick={() => jump('review')}>
            <Icon name="ui/list-checks" size={14} />
            {activeQueue.revision !== doc?.revision
              ? t('检查已过期', 'Stale')
              : activeQueue.diagnostics.filter((d) => d.severity !== 'warning').length +
                ' ' +
                t('错误', 'errors') +
                ' · ' +
                activeQueue.diagnostics.filter((d) => d.severity === 'warning').length +
                ' ' +
                t('警告', 'warnings')}
            {activeQueue.diagnostics.length > 0 &&
              ' · ' + (at + 1) + '/' + activeQueue.diagnostics.length}
          </button>
        )}
        <span>{doc ? (doc.read_only ? t('只读') : t('编辑')) : t('本地工作区')}</span>
      </footer>
      {context && (
        <div
          className="context-menu dropdown"
          style={{
            left: Math.min(context.x, window.innerWidth - 244),
            top: Math.max(0, Math.min(context.y, window.innerHeight - 355)),
          }}
        >
          {renderCommands([
            ...edit.groups[1].slice(0, 4),
            view.groups[0][0],
            ...(editor
              ? [
                  c(
                    '测量距离',
                    'ui/ruler',
                    () => changeTool('measure'),
                    false,
                    prefs.keys.measure.toUpperCase(),
                  ),
                ]
              : []),
            ...(doc?.kind === 'pcb'
              ? [
                  c(
                    '选择过滤',
                    'ui/list-checks',
                    () => jump('filter'),
                    false,
                    prefs.keys.filter.toUpperCase(),
                  ),
                  c(
                    '线宽来源',
                    'ui/sliders-horizontal',
                    () => jump('widthSource'),
                    !editable,
                    prefs.keys.width.toUpperCase(),
                  ),
                  c('线宽复核', 'ui/git-compare', () => jump('widthReview'), imported),
                ]
              : []),
            ...(['sch', 'pcb'].includes(doc?.kind || '')
              ? [c('引脚联动', 'ui/link-2', () => jump('project'))]
              : []),
            tools.groups[0][0],
          ])}
        </div>
      )}
      {dialog === 'compare' && doc && !imported && (
        <CompareRevisions key={doc.id} doc={doc} workspace={ws} close={() => setDialog('')} />
      )}
      {dialog === 'channels' && doc?.kind === 'sch' && !imported && (
        <Channels key={doc.id} doc={doc} workspace={ws} close={() => setDialog('')} refresh={refresh} />
      )}
      {dialog === 'application' && (doc?.kind === 'sch' || doc?.kind === 'pcb') && !imported && (
        <Suspense fallback={<div role="status">{t('处理中…', 'Working…')}</div>}>
          <ApplicationDesign
            key={doc.id}
            doc={doc}
            editable={editable}
            close={() => setDialog('')}
            refresh={refresh}
            notify={setNotice}
          />
        </Suspense>
      )}
      {dialog === 'panelize' && doc?.kind === 'pcb' && !imported && (
        <Panelize key={doc.id} doc={doc} close={() => setDialog('')} notify={setNotice} />
      )}
      {dialog === 'stackup' && doc?.kind === 'pcb' && (
        <StackupEditor doc={doc} close={() => setDialog('')} refresh={refresh} notify={setNotice}/>
      )}
      {newKind && (
        <NewDialog
          initial={newKind}
          templates={() => jump('template')}
          close={() => setNewKind(null)}
          submit={async (kind, name, count) => {
            await pages.open(() => request('document.new', { kind, ...(name ? { name } : {}), ...(kind === 'pcb' && count !== 2 && {layer_count: count}) }));
            setNewKind(null);
            setNotice(t('已创建', 'Created ') + t(types[kind].title));
          }}
        />
      )}
      {closeTarget && (
        <Dialog title={t('保存文档更改')} close={() => setCloseTarget(null)}>
          <div className="dialog-body">
            {closeTarget.kind === 'pcb' && loadDraft(closeTarget) && (
              <p role="alert">
                {t(
                  '此板还有未应用的规则草稿。请先返回规则页应用，或放弃文档和草稿。',
                  'This board has pending rule edits. Review them first or discard the document changes and draft.',
                )}
              </p>
            )}
            <p>
              “{closeTarget.name}
              {t('” 包含未保存的更改。')}
            </p>
          </div>
          <footer>
            <button onClick={() => setCloseTarget(null)}>{t('取消')}</button>
            <button onClick={() => close(closeTarget, true)}>{t('放弃更改')}</button>
            {closeTarget.kind === 'pcb' && loadDraft(closeTarget) ? (
              <button
                className="primary"
                onClick={async () => {
                  setCloseTarget(null);
                  await activate(closeTarget);
                  jump('rules');
                }}
              >
                {t('查看规则草稿', 'Review rule draft')}
              </button>
            ) : (
              <button
                className="primary"
                onClick={async () => {
                  const saved = await save(false, closeTarget);
                  if (saved) await close(saved);
                }}
              >
                {t('保存并关闭')}
              </button>
            )}
          </footer>
        </Dialog>
      )}
      {doc && dialog === 'grid' && (
        <GridSettings
          grid={grid}
          close={() => setDialog('')}
          save={async (grid_nm) => {
            await guard(async () => {
              if (imported) setImportedGrid(grid_nm);
              else await mutate('document.configure', { changes: { grid_nm } });
              setDialog('');
            });
          }}
        />
      )}
      {doc?.kind === 'pcb' &&
        !imported &&
        (['rules', 'classes', 'widths', 'widthReview'].includes(dialog) ||
          dialog.startsWith('rule:')) && (
          <RuleManager
            key={doc.id}
            doc={doc}
            initial={
              dialog.startsWith('rule:')
                ? (dialog.slice(5) as RulePage)
                : dialog === 'widthReview'
                  ? 'review'
                  : dialog === 'widths'
                    ? 'widths'
                    : dialog === 'classes'
                      ? 'classes'
                      : 'global'
            }
            selected={selection}
            onSelect={focusObjects}
            refresh={refresh}
            onOptimizePower={(net) => {
              setPowerNet(net);
              jump('sim:power');
            }}
            close={() => setDialog('')}
            locate={locateDiagnostic}
            notify={setNotice}
            save={async (rules, expected_revision) => {
              await mutate('document.rules', { rules, expected_revision });
            }}
          />
        )}
      {doc?.kind === 'pcb' && !imported && dialog === 'design-task' && (
        <DesignTask
          unconnected={connectivity.report?.unconnected_count}
          key={doc.id}
          doc={doc}
          close={() => setDialog('')}
          notify={setNotice}
          refresh={refresh}
        />
      )}
      {doc?.kind === 'pcb' && !imported && dialog === 'cleanup' && (
        <CleanupDialog
          key={doc.id}
          doc={doc}
          selected={selection}
          close={() => setDialog('')}
          locate={locateDiagnostic}
          notify={setNotice}
          refresh={refresh}
        />
      )}
      {doc && ['netlist', 'pcb', 'bom', 'export'].includes(dialog) && (
        <ExchangeDialog
          mode={dialog as 'netlist' | 'pcb' | 'bom' | 'export'}
          doc={doc}
          workspace={ws}
          close={() => setDialog('')}
          refresh={refresh}
          openBoard={pages.open}
          focusAdded={(target, ids) => {
            pendingFocus.current = { doc: target, id: ids[0], ids };
            setNotice(
              t('新增封装待布局', 'New footprints awaiting placement') + ' · ' + ids.length,
            );
          }}
        />
      )}
      {doc && (dialog === 'net' || dialog === 'layer') && (
        <SelectionDialog
          doc={doc}
          selected={picked}
          mode={dialog}
          close={() => setDialog('')}
          run={(updates) => mutate('object.update_many', { updates })}
        />
      )}
      {doc && dialog === 'array' && (
        <PadArray
          doc={doc}
          layer={layer}
          pad={picked.find((o) => o.type === 'pad')}
          close={() => setDialog('')}
          run={mutate}
          notify={setNotice}
        />
      )}
      {doc && dialog === 'ports' && (
        <PortTable doc={doc} run={mutate} close={() => setDialog('')} notify={setNotice} />
      )}
      {doc && dialog === '3d' && (
        <Suspense fallback={<div role="status">{t('正在加载三维装配…')}</div>}>
          <BoardStudio
            openManufacturing={() => jump('fab:mask')}
            key={doc.id}
            doc={doc}
            onClose={() => setDialog('')}
          />
        </Suspense>
      )}
      {doc && !imported && dialog === 'part-origins' && (
        <PartOrigins
          key={doc.id + ':' + doc.revision}
          doc={doc}
          initial={picked.length === 1 ? picked[0].id : undefined}
          locate={(id) => focusObjects([id])}
          view={(id) => {
            focusObjects([id]);
            showModel(doc.kind === 'pcb' ? 'land' : 'symbol');
          }}
          close={() => setDialog('')}
        />
      )}
      {dialog === 'parts-build' && (
        <PartBuilder
          close={() => setDialog('')}
          inspect={(path) => guard(async () => {
            await openDocument(path);
            setDialog('');
          })}
        />
      )}
      {doc && (dialog === 'parts' || dialog === 'bind') && (
        <PartsPicker
          bind={dialog === 'bind' ? picked[0] : undefined}
          setup={{
            build: () => jump('parts-build'),
            create: (kind) => {
              setDialog('');
              setNewKind(kind);
            },
            open: () => {
              setDialog('');
              void open();
            },
            opened: ws.documents.filter((o) => o.kind === 'intlib'),
            activate: (target) => {
              setDialog('');
              void activate(target);
            },
          }}
          continuous={(part) => {
            setTool('component');
            setModel(false);
            setPlacement(part);
            setDialog('');
          }}
          key={doc.id + ':' + doc.revision}
          documentId={doc.id}
          revision={doc.revision}
          onClose={() => setDialog('')}
          onPlaced={() => void refresh()}
        />
      )}
      {doc && (dialog === 'engineering' || dialog === 'erc' || dialog.startsWith('eng:')) && (
        <Engineering
          initialMode={dialog.startsWith('eng:') ? (dialog.slice(4) as Mode) : undefined}
          doc={doc}
          openClasses={() => setDialog('classes')}
          key={doc.id}
          selected={selection}
          close={() => setDialog('')}
          refresh={refresh}
          notify={setNotice}
        />
      )}
      {doc?.kind === 'sch' && dialog === 'simulation' && !imported && (
        <Suspense fallback={<div role="status">{t('正在加载仿真工具…')}</div>}>
          <CircuitSimulation
            key={doc.id + ':' + doc.revision}
            doc={doc}
            selection={selection}
            locate={locateDiagnostic}
            close={() => setDialog('')}
          />
        </Suspense>
      )}
      {doc?.kind === 'pcb' &&
        (dialog === 'simulation' || dialog.startsWith('sim:')) &&
        !imported && (
          <Suspense fallback={<div role="status">{t('正在加载仿真工具…')}</div>}>
            <SimulationPanel
              focus={dialog.startsWith('sim:') ? (dialog.slice(4) as SimulationFocus) : undefined}
              powerNet={dialog === 'sim:power' ? powerNet : undefined}
              refresh={refresh}
              locate={locateDiagnostic}
              doc={doc}
              key={doc.id}
              close={() => setDialog('')}
            />
          </Suspense>
        )}
      {doc && (dialog === 'outputs' || dialog.startsWith('fab:')) && (
        <BoardOutputs
          openStudio={() => jump('3d')}
          initialPage={dialog.startsWith('fab:') ? (dialog.slice(4) as OutputPage) : undefined}
          key={doc.id}
          doc={doc}
          locate={locateDiagnostic}
          close={() => setDialog('')}
        />
      )}
      {doc?.kind === 'pcb' && dialog === 'connections' && (
        <BoardConnections
          key={doc.id}
          doc={doc}
          report={connectivity.report}
          error={connectivity.error}
          close={() => setDialog('')}
          locate={locateConnection}
          route={(wire, report) => locateConnection(wire, report, true)}
        />
      )}
      {dialog === 'check' && (
        <Dialog title={t('文档检查')} close={() => setDialog('')}>
          <div className="dialog-body">
            {checkIsStale && <p role="status">{t('文档已修改或切换，请重新检查。')}</p>}
            <Diagnostics
              items={issues}
              canLocate={(d) => !!doc && !!diagnosticTarget(doc, d)}
              locateDisabled={checkIsStale}
              onLocate={(d) => {
                if (checkedDocument) locateDiagnostic(d, checkedDocument);
              }}
            />
            {activeQueue && (
              <button onClick={() => jump('review')}>
                {t('对比与复核', 'Compare and review')}
              </button>
            )}
            {checkIsStale && <button onClick={validate}>{t('重新检查')}</button>}
          </div>
        </Dialog>
      )}
      {dialog === 'table' && (
        <Dialog wide title={t('对象表格')} close={() => setDialog('')}>
          <div className="dialog-body">
            <input
              placeholder={t('搜索类型、位号、编号或网络')}
              value={tableFilter}
              onChange={(e) => setTableFilter(e.target.value)}
            />
            <div className="table-scroll">
              <table>
                <thead>
                  <tr>
                    <th>{t('类型')}</th>
                    <th>{t('名称')}</th>
                    <th>X (mm)</th>
                    <th>Y (mm)</th>
                    <th>{t('网络 / 层')}</th>
                  </tr>
                </thead>
                <tbody>
                  {objects
                    .filter((o) =>
                      [o.type, o.name, o.number, o.net]
                        .join(' ')
                        .toLowerCase()
                        .includes(tableFilter.toLowerCase()),
                    )
                    .slice(0, 1000)
                    .map((o) => (
                      <tr
                        key={o.id}
                        onClick={() => {
                          setSelection([o.id]);
                          setModel(false);
                          setDialog('');
                        }}
                      >
                        <td>{t(labels[o.type] || o.type)}</td>
                        <td>{objectName(o)}</td>
                        <td>{mm(o.x)}</td>
                        <td>{mm(o.y)}</td>
                        <td>{[o.net, o.layer].filter(Boolean).join(' / ')}</td>
                      </tr>
                    ))}
                </tbody>
              </table>
            </div>
            <small>
              {t('显示前 1,000 个匹配对象，共')} {objects.length} {t('个对象。')}
            </small>
          </div>
        </Dialog>
      )}
      {dialog === 'commands' && (
        <Search
          menus={[
            ...menus,
            {
              title: '设置中心',
              groups: [
                [
                  ...[
                    '外观与语言',
                    '工作空间',
                    '快捷键',
                    '单位与保存',
                    '显示与渲染',
                    '交互与拖动',
                    '板图与规则',
                    '仿真工况',
                  ].map((name, i) =>
                    c(name, 'ui/settings-2', () =>
                      jump(
                        'settings:' +
                          [
                            'appearance',
                            'layout',
                            'keys',
                            'units',
                            'display',
                            'routing',
                            'board',
                            'simulation',
                          ][i],
                      ),
                    ),
                  ),
                  ...(doc?.kind === 'pcb' && !imported
                    ? [
                        ...Object.entries(getSections())
                          .filter(([key]) => key !== 'review')
                          .map(([key, [name, icon]]) =>
                            c(name, icon, () => jump('rule:' + key), !editable),
                          ),
                        c(t('仿真覆盖缺项', 'Coverage gaps'), 'ui/layers', () => jump('sim:gaps')),
                        c(t('器件热源', 'Heat sources'), 'ui/zap', () => jump('sim:heat')),
                        c(t('制造预检', 'Preflight'), 'ui/list-checks', () =>
                          jump('fab:preflight'),
                        ),
                        c(t('Gerber 图层', 'Gerber layers'), 'ui/layers', () => jump('fab:gerber')),
                        c(t('交付清单', 'Release package'), 'ui/package', () =>
                          jump('fab:release'),
                        ),
                        c(t('贴装坐标', 'Placements'), 'ui/scan', () => jump('fab:position')),
                        c(t('钻孔与槽孔', 'Drills and slots'), 'ui/circle-dot', () =>
                          jump('fab:drill'),
                        ),
                        c(t('钢网开口', 'Paste apertures'), 'ui/grid-2x2', () => jump('fab:paste')),
                        c('供电与负载', 'ui/zap', () => jump('sim:loads')),
                        c('工况对比', 'ui/git-compare', () => jump('sim:compare')),
                        c('阻焊与丝印', 'ui/layers', () => jump('fab:mask')),
                        c('差分对', 'ui/route', () => jump('eng:route_pair')),
                        c('蛇形调长', 'ui/waypoints', () => jump('eng:tune')),
                        c('覆铜', 'ui/layers', () => jump('eng:pour')),
                      ]
                    : []),
                ],
              ],
            },
          ]}
          doc={doc}
          pick={(o) => focusObjects([o.id])}
          close={() => setDialog('')}
        />
      )}
      {dialog.startsWith('settings') && (
        <Settings
          page={(dialog.split(':')[1] || 'appearance') as SettingsPage}
          prefs={prefs}
          update={updatePrefs}
          temporary={temporary}
          doc={doc}
          view={boardView}
          jump={jump}
          close={() => setDialog('')}
        />
      )}
      {dialog === 'guide' && (
        <TaskGuide doc={doc} prefs={prefs} jump={jump} close={() => setDialog('')} />
      )}
      {dialog === 'recovery' && (
        <Recovery docs={ws.documents} doc={doc} open={pages.open} close={() => setDialog('')} />
      )}
      {dialog === 'template' && <TemplateDialog open={pages.open} close={() => setDialog('')} />}
      {dialog === 'project' && (
        <ProjectPanel
          docs={ws.documents}
          doc={doc}
          openFile={open}
          refresh={refresh}
          selection={selection}
          focus={openTarget}
          show={jump}
          close={() => setDialog('')}
        />
      )}
      {dialog === 'review' && doc && activeQueue && (
        <ReviewRecord
          report={activeQueue}
          old={previous}
          index={at}
          filter={filter}
          update={updateReview}
          doc={doc}
          close={() => setDialog('')}
          locate={locateDiagnostic}
          validate={validate}
        />
      )}
      {dialog === 'proposals' && (
        <Dialog title={t('Agent 编辑提案')} close={() => setDialog('')}>
          <div className="dialog-body">
            {!proposals.length ? (
              <div className="empty compact">{t('当前没有待审批的编辑操作。')}</div>
            ) : (
              proposals.map((p) => (
                <section className="proposal" key={p.id}>
                  <h3>{p.method}</h3>
                  <small>
                    {p.document_id} · r{p.revision}
                  </small>
                  {p.preview && (
                    <ProposalPreview
                      doc={ws.documents.find((d) => d.id === p.document_id)}
                      preview={p.preview}
                    />
                  )}
                  <pre>{JSON.stringify(p.params, null, 2)}</pre>
                  <div className="action-row">
                    {['reject', 'approve'].map((a) => (
                      <button
                        key={a}
                        className={a === 'approve' ? 'primary' : ''}
                        onClick={() =>
                          guard(async () => {
                            await request('agent.' + a, { id: p.id });
                            await refreshProposals();
                            await refresh();
                            setNotice(a === 'approve' ? t('已执行编辑提案') : t('已拒绝编辑提案'));
                          })
                        }
                      >
                        {a === 'approve' ? t('批准并执行') : t('拒绝')}
                      </button>
                    ))}
                  </div>
                </section>
              ))
            )}
          </div>
        </Dialog>
      )}
      {dialog === 'messages' && (
        <Dialog title={t('操作消息')} close={() => setDialog('')}>
          <div className="dialog-body">
            {messages.current.map((m, i) => (
              <div className="log-line" key={i}>
                <code>{m.time}</code>
                <span>{m.text}</span>
              </div>
            ))}
          </div>
        </Dialog>
      )}
      {dialog === 'about' && (
        <Dialog title={t('关于 PCBCraft')} close={() => setDialog('')}>
          <div className="dialog-body">
            <h2>PCBCraft</h2>
            <p>{t('电子设计工作台')}</p>
            <p>{t('Rust 设计引擎 · Tauri 桌面 · React 编辑器')}</p>
          </div>
        </Dialog>
      )}
    </div>
  );
}
