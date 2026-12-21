import { useCallback, useRef, useState } from 'react';
import { request } from './bridge';
import { displayWorkspace, type Workspace } from './model';

type Screen = { workspace: Workspace; page: string | null };
const empty: Workspace = { active: null, documents: [] };

// The open documents come from Rust. The displayed tab follows the user's most
// recent navigation, including Home, which has no corresponding Rust document.
export function useWorkspacePages() {
  const [screen, setScreen] = useState<Screen | null>(null);
  const navigation = useRef(0);
  const pending = useRef(Promise.resolve());

  const receive = useCallback((raw: Workspace, intent?: number, target = raw.active) => {
    const incoming = displayWorkspace(raw);
    setScreen((prior) => {
      const workspace =
        prior && (prior.workspace.sequence ?? 0) > (incoming.sequence ?? 0)
          ? prior.workspace
          : incoming;
      let page = prior ? prior.page : workspace.active;
      if (intent === navigation.current) page = target;
      if (page && !workspace.documents.some((d) => d.id === page)) page = workspace.active;
      return { workspace, page };
    });
  }, []);

  const refresh = useCallback(async () => {
    receive(await request<Workspace>('workspace.get'));
  }, [receive]);

  // Commands that set Rust's active document must execute in click order even
  // if the IPC schedules them on different workers. A cached tab paints immediately.
  const enqueue = useCallback((operation: () => Promise<void>) => {
    const result = pending.current.then(operation);
    pending.current = result.catch(() => {});
    return result;
  }, []);

  function home() {
    navigation.current++;
    setScreen((s) => s && { ...s, page: null });
  }

  function activate(id: string) {
    const intent = ++navigation.current;
    setScreen((s) => s && { ...s, page: id });
    return enqueue(async () => {
      try {
        await request('document.activate', { document_id: id, include_documents: false });
      } catch (error) {
        if (intent !== navigation.current) return;
        receive(await request<Workspace>('workspace.get'), intent);
        throw error;
      }
    });
  }

  function open(operation: () => Promise<Workspace>) {
    const intent = ++navigation.current;
    return enqueue(async () => receive(await operation(), intent));
  }

  function close(operation: () => Promise<Workspace>) {
    return enqueue(async () => receive(await operation()));
  }

  const externalOpen = useCallback(
    async (id: string) => {
      const intent = ++navigation.current;
      await enqueue(async () => {
        const workspace = await request<Workspace>('workspace.get');
        if (!workspace.documents.some((d) => d.id === id)) return;
        if (workspace.active !== id && intent === navigation.current)
          await request('document.activate', { document_id: id, include_documents: false });
        receive(workspace, intent, id);
      });
    },
    [enqueue, receive],
  );

  return {
    workspace: screen?.workspace ?? empty,
    doc: screen?.workspace.documents.find((d) => d.id === screen.page),
    ready: screen !== null,
    receive,
    refresh,
    home,
    activate,
    open,
    close,
    externalOpen,
  };
}
