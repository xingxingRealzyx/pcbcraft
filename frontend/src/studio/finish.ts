import { t } from '../i18n';
import type { Doc } from '../model';

// Preview colours only. Copper beneath the mask gets a separate, lighter tint.
export const finishes = [
  { name: '绿色', mask: '#13765B', traces: '#299678' },
  { name: '紫色', mask: '#7843A1', traces: '#9861BD' },
  { name: '红色', mask: '#BD333E', traces: '#DD5057' },
  { name: '黄色', mask: '#DEA617', traces: '#F4C444' },
  { name: '蓝色', mask: '#205AB7', traces: '#377BDA' },
  { name: '白色', mask: '#F1F2EC', traces: '#FFFFFF', blackInk: true },
  { name: '黑色', mask: '#28303A', traces: '#444D58' },
  { name: '粉色', mask: '#D66695', traces: '#F18DB6' },
  { name: '哑绿', mask: '#275D49', traces: '#417F65', matte: true },
  { name: '哑黑', mask: '#15191F', traces: '#313840', matte: true },
];
const en = [
  'Green',
  'Purple',
  'Red',
  'Yellow',
  'Blue',
  'White',
  'Black',
  'Pink',
  'Matte green',
  'Matte black',
];
export function finishName(index: number) {
  return t(finishes[index].name, en[index]);
}

// Preview preference only. Unsaved documents are intentionally session-local.
const session = new Map<string, number>();
const key = (doc: Doc) => 'pcbcraft.finish.1/' + doc.path;
export function readFinish(doc: Doc) {
  try {
    if (doc.path) {
      const saved = localStorage.getItem(key(doc));
      const index = finishes.findIndex((f) => f.mask === saved);
      if (index >= 0) return index;
    }
  } catch {
    /* restricted storage */
  }
  return session.get(doc.id) ?? 0;
}
export function writeFinish(doc: Doc, index: number) {
  if (!finishes[index]) return;
  session.set(doc.id, index);
  try {
    if (doc.path) localStorage.setItem(key(doc), finishes[index].mask);
  } catch {
    /* retain session value */
  }
}
