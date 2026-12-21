import { useLayoutEffect, useState } from 'react';
import type { Language } from './i18n';
import { desktopState, request } from './bridge';

export type Unit = 'mm' | 'mil';
export const actions = {
  select: '选择',
  fit: '适合窗口',
  route: '交互布线',
  measure: '测量',
  width: '线宽来源',
  filter: '选择过滤',
};
export type Shortcut = keyof typeof actions;
export type Preferences = {
  language: Language;
  theme: 'system' | 'light' | 'dark';
  unit: Unit;
  density: 'normal' | 'compact';
  layout: 'design' | 'review' | 'focus';
  keys: Record<Shortcut, string>;
  snapshots: boolean;
  interval: number;
};
export const defaults: Preferences = {
  language: 'zh',
  theme: 'system',
  unit: 'mm',
  density: 'normal',
  layout: 'design',
  keys: { select: 'v', fit: 'f', route: 'x', measure: 'm', width: 'w', filter: 'q' },
  snapshots: true,
  interval: 60,
};
export function validKey(key: string, action: Shortcut) {
  return /^[a-z]$/.test(key) && !['r', 'l'].includes(key) && (key !== 'v' || action === 'select');
}
const storageKey = 'pcbcraft.workbench.v1';
type FileProfile = { prefs: Preferences; temporary: boolean };

async function loadFileProfile(): Promise<FileProfile | undefined> {
  if (!('__TAURI_INTERNALS__' in window)) return;
  const info = await request<{ file_preferences?: boolean }>('system.info').catch(() => undefined);
  if (info?.file_preferences !== true) return;
  try {
    return { prefs: await request<Preferences>('preferences.get'), temporary: false };
  } catch {
    // An unreadable shared file must not redirect updates to localStorage.
    return { prefs: defaults, temporary: true };
  }
}

// Resolve the source before rendering. This also keeps synchronous consumers
// (unit formatting, keyboard shortcuts) consistent with the first frame.
const fileProfile = await loadFileProfile();
let pendingWrite = Promise.resolve();
let writeSequence = 0;
let unsaved: Partial<Preferences> = {};

export function readPreferences(): Preferences {
  if (fileProfile) return fileProfile.prefs;
  try {
    const raw = JSON.parse(localStorage.getItem(storageKey) || '{}');
    const prefs = { ...defaults };
    for (const [key, allowed] of Object.entries({
      language: ['zh', 'en'],
      theme: ['system', 'light', 'dark'],
      density: ['normal', 'compact'],
      unit: ['mm', 'mil'],
      layout: ['design', 'review', 'focus'],
      interval: [30, 60, 180, 300],
      snapshots: [true, false],
    }))
      if ((allowed as unknown[]).includes(raw[key])) Object.assign(prefs, { [key]: raw[key] });
    const keys = Object.keys(defaults.keys) as Shortcut[];
    if (
      keys.every((key) => typeof raw.keys?.[key] === 'string' && validKey(raw.keys[key], key)) &&
      new Set(keys.map((key) => raw.keys[key])).size === keys.length
    )
      prefs.keys = Object.fromEntries(
        keys.map((key) => [key, raw.keys[key]]),
      ) as Preferences['keys'];
    return prefs;
  } catch {
    return defaults;
  }
}
const system = matchMedia('(prefers-color-scheme: dark)');
function apply(prefs: Preferences) {
  const root = document.documentElement;
  root.lang = prefs.language === 'en' ? 'en' : 'zh-CN';
  root.dataset.themeMode = prefs.theme;
  root.dataset.theme = prefs.theme === 'system' ? (system.matches ? 'dark' : 'light') : prefs.theme;
  root.dataset.density = prefs.density;
  root.dataset.unit = prefs.unit;
}
apply(readPreferences());
export function usePreferences() {
  const [prefs, set] = useState(readPreferences);
  const [temporary, setTemporary] = useState(fileProfile?.temporary ?? false);
  useLayoutEffect(() => {
    const follow = () => apply(prefs);
    const sync = (event: StorageEvent) => {
      if (fileProfile || event.key !== storageKey) return;
      const incoming = readPreferences();
      apply(incoming);
      set(incoming);
    };
    follow();
    desktopState();
    system.addEventListener('change', follow);
    window.addEventListener('storage', sync);
    return () => {
      system.removeEventListener('change', follow);
      window.removeEventListener('storage', sync);
    };
  }, [prefs]);
  function update(changes: Partial<Preferences>) {
    const next = { ...(fileProfile?.prefs ?? prefs), ...changes };
    apply(next);
    set(next);
    if (fileProfile) {
      fileProfile.prefs = next;
      const pending = ++writeSequence;
      desktopState('preference-file', true);
      // Serialize writes in click order. Send just the changed fields so
      // unrelated edits made by a CLI process survive a desktop update.
      pendingWrite = pendingWrite.then(async () => {
        unsaved = { ...unsaved, ...changes };
        try {
          const saved = await request<Preferences>('preferences.set', { changes: unsaved });
          unsaved = {};
          fileProfile.temporary = false;
          if (fileProfile.prefs === next) {
            fileProfile.prefs = saved;
            apply(saved);
            set(saved);
          }
        } catch {
          // Retry these fields on the next edit, keeping the local choice
          // visible until a complete write succeeds or the window closes.
          fileProfile.temporary = true;
        } finally {
          setTemporary(fileProfile.temporary);
          if (pending === writeSequence) {
            desktopState('preference-file', false);
          }
        }
      });
      return;
    }
    try {
      localStorage.setItem(storageKey, JSON.stringify(next));
      setTemporary(false);
    } catch {
      setTemporary(true);
    }
  }
  return { prefs, update, temporary };
}
export function unitName(): Unit {
  return document.documentElement.dataset.unit === 'mil' ? 'mil' : 'mm';
}
const scales = { mm: 1_000_000, mil: 25_400 };
export function lengthText(nm: number, unit = unitName()) {
  return String(Number((nm / scales[unit]).toFixed(unit === 'mil' ? 5 : 6)));
}
export function parseLength(input: string, unit = unitName()): number | null {
  const m = input.trim().match(/^([+-]?(?:\d+(?:[.,]\d*)?|[.,]\d+))\s*(mm|mil)?$/i);
  if (!m) return null;
  const n = Math.round(
    Number(m[1].replace(',', '.')) * scales[(m[2]?.toLowerCase() || unit) as Unit],
  );
  return Number.isSafeInteger(n) ? n : null;
}
