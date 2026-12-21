import { t } from './i18n';
import { useEffect, useRef, useState } from 'react';
import type { Diagnostic, Obj } from './model';
import { request } from './bridge';
import type { RouteStyle } from './routing';

export type TrackDrag = {
  document_id: string;
  expected_revision: number;
  ids: string[];
  shove_vias?: boolean;
  dx: number;
  dy: number;
  handle?: 'start' | 'mid' | 'end';
  style: RouteStyle;
};
export type DragResult = {
  routed: boolean;
  committed: boolean;
  limited?: boolean;
  applied_delta?: { dx: number; dy: number };
  removed_ids?: string[];
  refill_zones?: boolean;
  segments: Obj[];
  moved_objects: Obj[];
  diagnostics: Diagnostic[];
};

export async function dragTracks(gesture: TrackDrag, preview: boolean, allowPartial = false): Promise<DragResult> {
  try {
    return await request<DragResult>('board.drag_tracks', { ...gesture, preview, allow_partial: allowPartial });
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    const diagnostic = message === '未知方法：board.drag_tracks'
      ? { code: 'DRAG_UNAVAILABLE', message: t('请保存工作并重新启动 PCBCraft，以启用走线拖动推挤。','Save your work and restart PCBCraft to enable shove dragging.') }
      : { code: 'DRAG_ERROR', message: String(error) };
    return { routed: false, committed: false, segments: [], moved_objects: [], diagnostics: [diagnostic] };
  }
}

// The native solver shares a session with document edits. Keep at most one
// preview in flight, and sample the most recent pointer position for the next.
export function useDragPreview(gesture: TrackDrag | null, allowPartial: boolean) {
  const pending = useRef<TrackDrag | null>(null);
  const running = useRef(false);
  const [reply, setReply] = useState<{ input: TrackDrag; result: DragResult } | null>(null);
  useEffect(() => {
    pending.current = gesture;
    async function drain() {
      if (running.current) return;
      running.current = true;
      try {
        while (pending.current) {
          const input = pending.current;
          pending.current = null;
          const result = await dragTracks(input, true, allowPartial);
          setReply({ input, result });
        }
      } finally { running.current = false; }
    }
    if (!gesture) { setReply(null); return; }
    void drain();
    return () => { pending.current = null; };
  }, [gesture, allowPartial]);
  // Each pointer-down captures its own ids array. While the next position is
  // being solved, keep showing the last solved geometry from this gesture.
  return gesture && reply?.input.ids === gesture.ids ? reply : null;
}
