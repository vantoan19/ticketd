import { useCallback, useEffect, useState, type ReactNode } from "react";
import {
  WorkspaceChangeProvider,
  WorkspaceScopeProvider,
} from "@/lib/workspace-change";
import {
  pollWorkspaceChanges,
  sampling,
  watchConnectorDirectory,
  type ChangeSignal,
} from "./change-signal";
import { createReads } from "./engine";
import { ReadsContext } from "./reads-context";
import { runReplaceResets } from "./replace-hooks";

/**
 * The root of workspace reads. It owns the cache and the change signal (the
 * core's change token, polled every two seconds, unless a test passes its own),
 * and keeps feeding `useWorkspaceChange` for views not yet on this module. The
 * signal is read once, on mount.
 */
export function WorkspaceReads({
  signal,
  children,
}: {
  signal?: ChangeSignal;
  children: ReactNode;
}) {
  const [version, setVersion] = useState(0);
  const [scope, setScope] = useState(() => Symbol());
  const [polled] = useState(() => pollWorkspaceChanges());
  const source = signal ?? polled;
  const moved = useCallback((replaced = false) => {
    if (replaced) {
      runReplaceResets();
      setScope(Symbol());
    }
    setVersion((value) => value + 1);
  }, []);
  const [reads] = useState(() => createReads(source, moved));
  const [ready, setReady] = useState(!source[sampling]);
  useEffect(() => {
    let attached = true;
    const stopWatching = watchConnectorDirectory(() =>
      reads.changedRead(["read", "connector-directory", null]),
    );
    const stop = source.subscribe(
      reads.changed,
      reads.unchanged,
      reads.reconcile,
    );
    const gate = source[sampling];
    if (gate) {
      void (gate.wait() ?? Promise.resolve()).then(() => {
        if (attached) setReady(true);
      });
    }
    return () => {
      attached = false;
      stop();
      stopWatching();
    };
  }, [source, reads]);
  if (!ready) return null;
  return (
    <ReadsContext.Provider value={reads}>
      <WorkspaceChangeProvider value={version}>
        <WorkspaceScopeProvider value={scope}>
          {children}
        </WorkspaceScopeProvider>
      </WorkspaceChangeProvider>
    </ReadsContext.Provider>
  );
}
