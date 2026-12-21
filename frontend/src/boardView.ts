import { copperKey, copperNames } from './stackup';
import { t } from './i18n';
import { useMemo, useReducer } from 'react';
import { boardLayers, defaultGrid, hiddenLayers, type BoardFace, type Doc } from './model';
import type { GraphicsMode } from './CopperRenderer';
import type { RouteMode } from './routing';

type Viewport = { cx: number; cy: number; scale: number };
type FaceSettings = { layer?: string; visibility?: Record<string, boolean> };
type RouteStyle = '45' | 'orthogonal';
type Settings = {
  face?: BoardFace;
  faces?: Partial<Record<BoardFace, FaceSettings>>;
  routeStyle?: RouteStyle;
  routeMode?: RouteMode;
  graphicsMode?: GraphicsMode;
  dragMode?: 'shove' | 'direct';
  gridNm?: number;
  airwires?: boolean;
  viewport?: Viewport;
};

const prefix = 'pcbcraft.board-view.v1:';
const memory = new Map<string, Settings>();

function keyFor(doc?: Doc) {
  if (doc?.kind !== 'pcb' && doc?.kind !== 'pcblib') return '';
  const identity = [doc.path || doc.id];
  if (doc.kind === 'pcblib' && typeof doc.data.asset_id === 'string')
    identity.push(doc.data.asset_id);
  return (doc.path ? prefix : 'unsaved:') + JSON.stringify(identity);
}

function read(key: string): Settings {
  const cached = memory.get(key);
  if (cached) return cached;
  let settings: Settings = {};
  if (key.startsWith(prefix)) {
    try {
      const value = JSON.parse(localStorage.getItem(key) || 'null');
      if (value && typeof value === 'object' && !Array.isArray(value)) settings = value;
    } catch {
      // A damaged entry or an unavailable WebView store still permits editing.
    }
  }
  memory.set(key, settings);
  return settings;
}

function write(key: string, settings: Settings) {
  memory.set(key, settings);
  if (!key.startsWith(prefix)) return;
  try {
    localStorage.setItem(key, JSON.stringify(settings));
  } catch {
    // Open tabs keep their settings in memory when storage is unavailable.
  }
}

// Save As forks the view only after the design file has been written. Subsequent
// changes to either file keep their own path and independent settings.
export function copyBoardView(from: Doc, to: Doc) {
  const oldKey = keyFor(from),
    newKey = keyFor(to);
  if (!oldKey || !newKey || oldKey === newKey) return;
  write(newKey, { ...read(oldKey) });
  if (!from.path) memory.delete(oldKey);
}

export function forgetUnsavedBoardView(doc: Doc) {
  if (!doc.path) memory.delete(keyFor(doc));
}

export function useBoardView(doc?: Doc) {
  const key = keyFor(doc);
  const [, refresh] = useReducer((n: number) => n + 1, 0);
  const settings = read(key);
  const face: BoardFace = doc?.data.imported_kicad && settings.face === 'back' ? 'back' : 'front';
  const side = settings.faces?.[face];
  const routeStyle: RouteStyle = settings.routeStyle === 'orthogonal' ? 'orthogonal' : '45';
  const importedGrid = settings.gridNm ?? 50_000;
  const grid = doc?.data.imported_kicad
    ? (Number.isSafeInteger(importedGrid) && importedGrid > 0 ? importedGrid : 50_000)
    : doc?.data.grid_nm || defaultGrid(doc?.kind || 'pcb');
  const { layer, hidden } = useMemo(() => {
    const names = boardLayers(doc).map((l) => (typeof l === 'string' ? l : l.name));
    const fallback = doc?.data.imported_kicad
      ? face === 'front'
        ? 'F.Cu'
        : 'B.Cu'
      : names[0] || 'Top Layer';
    const hidden = hiddenLayers(doc, face);
    for (const name of names) {
      const visible = side?.visibility?.[copperKey(name)] ?? side?.visibility?.[name];
      if (visible === true) hidden.delete(name);
      if (visible === false) hidden.add(name);
    }
    for (const alias of ['Top', 'Top Layer', 'top_copper', 'F.Cu', 'Bottom', 'Bottom Layer', 'bottom_copper', 'B.Cu']) {
      if (names.some(n => copperKey(n) === copperKey(alias) && hidden.has(n))) hidden.add(alias);
    }
    return { layer: names.find(n => side?.layer && copperKey(n) === copperKey(side.layer)) ?? fallback, hidden };
  }, [doc?.data, doc?.kind, face, side]);

  function update(changes: Partial<Settings>) {
    if (!key) return;
    write(key, { ...read(key), ...changes });
    refresh();
  }
  function changeSide(changes: Partial<FaceSettings>) {
    const faces = read(key).faces;
    update({ faces: { ...faces, [face]: { ...faces?.[face], ...changes } } });
  }
  const boardViewport = useMemo(
    () =>
      key
        ? {
            current: () => {
              const v = read(key).viewport;
              return v &&
                typeof v.cx === 'number' &&
                Math.abs(v.cx) <= Number.MAX_SAFE_INTEGER &&
                typeof v.cy === 'number' &&
                Math.abs(v.cy) <= Number.MAX_SAFE_INTEGER &&
                Number.isFinite(v.scale) &&
                v.scale >= 0.03 &&
                v.scale <= 800
                ? v
                : undefined;
            },
            save: (viewport: Viewport) => write(key, { ...read(key), viewport }),
          }
        : undefined,
    [key],
  );

  return {
    face,
    layer,
    hidden,
    routeStyle,
    grid,
    setImportedGrid: (gridNm: number) => {
      if (!Number.isSafeInteger(gridNm) || gridNm <= 0) throw new Error(t('栅格间距必须为正整数纳米','Grid spacing must be a positive integer in nm'));
      update({ gridNm });
    },
    routeMode: settings.routeMode === 'shove' || settings.routeMode === 'walkaround' ? settings.routeMode : 'direct' as RouteMode,
    graphicsMode: settings.graphicsMode === 'webgl2' || settings.graphicsMode === 'canvas2d'
      ? settings.graphicsMode : 'auto' as const,
    setGraphicsMode: (graphicsMode: GraphicsMode) => update({ graphicsMode }),
    showAirwires: settings.airwires !== false,
    dragMode: settings.dragMode ?? 'shove',
    setDragMode: (dragMode: 'shove' | 'direct') => update({ dragMode }),
    boardViewport,
    setFace: (next: BoardFace) => update({ face: next }),
    setLayer: (layer: string) => changeSide({ layer }),
    showCopper: (only?: string) => {
      if (!doc) return;
      const visibility = { ...read(key).faces?.[face]?.visibility };
      for (const n of copperNames(doc.data)) visibility[n] = !only || copperKey(only) === n;
      changeSide({visibility});
    },
    toggleLayer: (name: string) =>
      changeSide({ visibility: { ...read(key).faces?.[face]?.visibility, [copperKey(name)]: hidden.has(name) } }),
    revealLayers: (names: string[]) => {
      const visibility = { ...read(key).faces?.[face]?.visibility };
      for (const name of names) visibility[copperKey(name)] = true;
      changeSide({ visibility });
    },
    setRouteStyle: (next: RouteStyle) => update({ routeStyle: next }),
    setRouteMode: (next: RouteMode) => update({ routeMode: next }),
    setShowAirwires: (next: boolean) => update({ airwires: next }),
  };
}
