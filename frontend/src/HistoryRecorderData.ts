import type { Doc } from './model';

// Keep only the editor's 2D canvas and a small, explicit summary. Never retain
// document paths, STEP resources, the workspace, other tabs, or desktop pixels.
export const MAX_FRAMES = 180;
export const MAX_BYTES = 24 * 1024 * 1024;
const edits = new Map<string, string>();

export function markHistoryEdit(documentId: string, revision: number, method: string) {
  const action = (
    {
      'board.set_stackup': '调整叠层',
      'document.undo': '撤销',
      'document.redo': '重做',
      'document.rules': '调整设计规则',
      'board.optimize_power': '优化供电走线',
      'board.width_trial': '批量调整线宽',
      'board.reroute_track': '局部重布',
      'task.adopt': '采纳 AI 设计方案',
      'parts.bind': '绑定器件模型',
      'board.route_bus': '总线协同布线',
      'board.beautify': '整理走线',
      'board.optimize_topology': '优化路径',
      'board.teardrops': '调整泪滴',
      'board.cleanup': '布线清理',
      'document.configure': '更改文档设置',
      'object.update': '修改图元',
      'object.update_many': '批量修改图元',
      'object.remove': '删除图元',
      'object.remove_many': '批量删除图元',
      'document.clipboard_paste': '粘贴图元',
    } as Record<string, string>
  )[method];
  if (action) edits.set(documentId + '/' + revision, action);
  if (edits.size > 64) edits.delete(edits.keys().next().value!);
}

export type Frame = {
  revision: number;
  time: string;
  action: string;
  face: string;
  count: number;
  image: Blob;
};
export type Timeline = {
  frames: Frame[];
  skipped: number;
  paused: boolean;
  seen?: number;
};
export function supported(doc?: Doc | null) {
  return doc?.kind === 'sch' || doc?.kind === 'pcb';
}
function action(doc: Doc, last?: Frame) {
  const key = doc.id + '/' + doc.revision;
  const known = edits.get(key);
  edits.delete(key);
  if (known) return known;
  const objects = doc.data.objects;
  if (!last) return !doc.path && !objects.length ? '新建文档' : '初始画面';
  if (doc.revision > last.revision + 1) return '修订快照';
  if (objects.length < last.count) return '移除图元';
  if (objects.length === last.count) return '修改设计';
  const delta = objects.slice(last.count);
  const kinds = new Set(delta.map((o) => o.type));
  if (kinds.has('track')) return kinds.has('via') ? '换层布线' : '布线';
  if (kinds.has('component')) return '放置器件';
  if (kinds.has('footprint')) return '放置封装';
  return (
    (
      {
        via: '添加过孔',
        pad: '添加焊盘',
        wire: '连接导线',
        zone: '添加覆铜',
        outline: '绘制板框',
        net_label: '标注网络',
        text: '放置文字',
        no_connect: '标记未连接',
      } as Record<string, string>
    )[delta[0].type] ?? '新增图元'
  );
}

export class Records {
  private tabs = new Map<string, Timeline>();
  private pending = 0;
  get(id: string): Timeline {
    let timeline = this.tabs.get(id);
    if (!timeline) {
      timeline = { frames: [], paused: false, skipped: 0 };
      this.tabs.set(id, timeline);
      while (this.tabs.size > 6) this.tabs.delete(this.tabs.keys().next().value!);
    }
    return timeline;
  }
  private trim(active: string) {
    const timeline = this.get(active);
    this.tabs.delete(active);
    this.tabs.set(active, timeline);
    let bytes = 0;
    for (const tab of this.tabs.values()) {
      while (tab.frames.length > MAX_FRAMES) {
        tab.frames.shift();
        tab.skipped++;
      }
      for (const frame of tab.frames) bytes += frame.image.size;
    }
    for (const tab of this.tabs.values()) {
      while (bytes > MAX_BYTES && tab.frames.length) {
        bytes -= tab.frames.shift()!.image.size;
        tab.skipped++;
      }
    }
  }
  // Called on revisions only. Each asynchronous encode owns its snapshot;
  // completion order may differ from edit order.
  observe(doc: Doc, source: HTMLCanvasElement, notify: () => void) {
    const { id, revision } = doc;
    const tab = this.get(id);
    if (tab.seen === revision) return;
    const view = JSON.parse(source.dataset.view || '{}');
    if (view.document_id !== id || view.revision !== revision || !source.width || !source.height)
      return;
    tab.seen = revision;
    if (tab.paused) return;
    if (this.pending >= 3) {
      tab.skipped++;
      notify();
      return;
    }
    const ratio = Math.min(1, 1600 / source.width, 960 / source.height);
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(source.width * ratio));
    canvas.height = Math.max(1, Math.round(source.height * ratio));
    const context = canvas.getContext('2d');
    if (!context) return;
    context.drawImage(source, 0, 0, canvas.width, canvas.height);
    const frame: Frame = {
      revision,
      time: new Date().toISOString(),
      count: doc.data.objects.length,
      action: action(doc, tab.frames.at(-1)),
      image: new Blob(),
      face: doc.kind === 'sch' ? '原理图' : view.board_face === 'back' ? 'PCB 底层' : 'PCB 顶层',
    };
    tab.frames.push(frame);
    this.trim(id);
    this.pending++;
    canvas.toBlob(
      (blob) => {
        this.pending--;
        if (!tab.frames.includes(frame) || this.tabs.get(id) !== tab) return;
        if (!blob || !blob.size) {
          tab.frames.splice(tab.frames.indexOf(frame), 1);
          tab.skipped++;
        } else {
          frame.image = blob;
          this.trim(id);
        }
        notify();
      },
      'image/jpeg',
      0.92,
    );
  }
}

function imageUri(blob: Blob) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error);
    reader.onload = () => resolve(String(reader.result));
    reader.readAsDataURL(blob);
  });
}
export async function archive(name: string, kind: string, frames: Frame[]) {
  const header = JSON.stringify({ format: 'pcbcraft.history/1', name, kind });
  // Use separate blob chunks. A single JSON.stringify of all base64 data
  // would retain multiple complete copies of a long session in the WebView.
  const chunks: BlobPart[] = [header.slice(0, -1), ',"frames":['];
  for (const frame of frames) {
    if (chunks.length > 2) chunks.push(',');
    chunks.push(JSON.stringify({ ...frame, image: await imageUri(frame.image) }));
  }
  chunks.push(']}');
  return new Blob(chunks, { type: 'application/json' });
}

export async function openArchive(file: File) {
  if (file.size > 34 * 1024 * 1024) throw Error('记录文件过大');
  const record = JSON.parse(await file.text());
  if (
    record?.format !== 'pcbcraft.history/1' ||
    !['sch', 'pcb'].includes(record.kind) ||
    typeof record.name !== 'string' ||
    !Array.isArray(record.frames) ||
    !record.frames.length ||
    record.frames.length > MAX_FRAMES
  )
    throw Error('无效的设计记录');
  const frames: Frame[] = [];
  let bytes = 0;
  for (const item of record.frames) {
    if (
      !Number.isSafeInteger(item?.revision) ||
      item.revision < 0 ||
      !Number.isSafeInteger(item.count) ||
      item.count < 0 ||
      ![item.time, item.action, item.face].every((v) => typeof v === 'string' && v.length < 96) ||
      !Number.isFinite(Date.parse(item.time)) ||
      typeof item.image !== 'string' ||
      !item.image.startsWith('data:image/jpeg;base64,')
    )
      throw Error('记录中的画面或修订信息不完整');
    const binary = atob(item.image.slice('data:image/jpeg;base64,'.length));
    bytes += binary.length;
    if (bytes > MAX_BYTES || !binary.startsWith('\xff\xd8\xff')) throw Error('记录中的画面不可用');
    const image = new Blob([Uint8Array.from(binary, (c) => c.charCodeAt(0))], {
      type: 'image/jpeg',
    });
    frames.push({
      revision: item.revision,
      count: item.count,
      time: item.time,
      action: item.action,
      face: item.face,
      image,
    });
  }
  return { name: record.name.slice(0, 180) as string, frames };
}
