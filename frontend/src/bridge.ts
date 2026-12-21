import { invoke } from '@tauri-apps/api/core';
import { t } from './i18n';
import { listen } from '@tauri-apps/api/event';

export function request<T = any>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  return invoke<T>('design_request', { method, params });
}
export function openFile(title = '打开文件'): Promise<string | null> {
  return invoke('file_dialog', { kind: 'open', title: t(title) });
}
export function saveFile(suggested: string): Promise<string | null> {
  return invoke('file_dialog', { kind: 'save', title: t('保存文件', 'Save file'), suggested });
}
export function chooseDirectory(title = '选择目录'): Promise<string | null> {
  return invoke('file_dialog', { kind: 'directory', title: t(title) });
}
export function onWorkspaceChanged(refresh: (opened?: string) => void) {
  return listen<{ opened?: string } | null>('workspace-changed', ({ payload }) =>
    refresh(payload?.opened),
  );
}

export function onDesignTaskChanged(documentId: string, refresh: () => void) {
  return listen<string | null>('design-task-changed', ({ payload }) => {
    if (payload === documentId) refresh();
  });
}

// A capture reads the same pixels the operator sees, including selection and hidden layers.
if ('__TAURI_INTERNALS__' in window) {
  void listen<{ id: number; image: boolean }>('view-capture-requested', async ({ payload }) => {
    const canvas = document.querySelector<HTMLCanvasElement>('.editor-canvas canvas');
    let data: Record<string, unknown> = { error: '当前页面没有二维设计画布' };
    if (canvas && canvas.dataset.view) {
      data = JSON.parse(canvas.dataset.view);
      if (payload.image) {
        const capture = document.createElement('canvas');
        const ratio = Math.min(1, 1200 / canvas.width, 850 / canvas.height);
        capture.width = Math.max(1, Math.round(canvas.width * ratio));
        capture.height = Math.max(1, Math.round(canvas.height * ratio));
        capture.getContext('2d')!.drawImage(canvas, 0, 0, capture.width, capture.height);
        data.image_size_px = [capture.width, capture.height];
        data.png = capture.toDataURL('image/png').split(',')[1];
      }
    }
    await request('view.publish', { id: payload.id, data });
  }).catch((error) => console.error(error));
}

// Keep native chrome and the close prompt in sync with the active workbench.
const draftOwners = new Set<string>();
let lastState = '';
export function desktopState(owner?: string, dirty = false) {
  if (owner) {
    if (dirty) draftOwners.add(owner);
    else draftOwners.delete(owner);
  }
  const english = document.documentElement.lang === 'en';
  const pending = draftOwners.size > 0;
  // Pass the choice, not the resolved color. Native windows must release
  // their appearance override when the user switches back to System.
  const theme = document.documentElement.dataset.themeMode ?? 'system';
  const state = String(english) + pending + theme;
  if (lastState === state) return;
  lastState = state;
  void invoke('workbench_state', { english, pending, theme }).catch(() => {
    lastState = '';
  });
}
