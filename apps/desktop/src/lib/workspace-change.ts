import {
  createContext,
  use,
  useContext,
  useEffect,
  useRef,
  useState,
} from "react";

// The version is provided by WorkspaceReads (lib/workspace-reads), which owns the change
// poll; it moves when the Workspace changed and when the desktop made its own write.
const WorkspaceChangeContext = createContext(0);

export const WorkspaceChangeProvider = WorkspaceChangeContext.Provider;

const WorkspaceScopeContext = createContext(Symbol());
export const WorkspaceScopeProvider = WorkspaceScopeContext.Provider;

/** A new identity when the whole Workspace is replaced, e.g. by a restore. */
export function useWorkspaceScope(): symbol {
  return useContext(WorkspaceScopeContext);
}

/**
 * Increases each time workspace data changed; use it as an effect dependency. It draws
 * the view that asks on every change: a view that does not `follow` gets 0 and is left alone.
 */
export function useWorkspaceChange(follow = true): number {
  return follow ? use(WorkspaceChangeContext) : 0;
}

/**
 * Follows `useWorkspaceChange(follow)` while `follow` is true and keeps the last
 * seen version while false, so hiding a view neither redraws it nor resets its
 * revision to 0.
 */
export function useLatchedWorkspaceChange(follow = true): number {
  const incoming = useWorkspaceChange(follow);
  const [version, setVersion] = useState(incoming);
  if (follow && version !== incoming) setVersion(incoming);
  return version;
}

/**
 * Runs `callback` when workspace data changed while `enabled`, never on mount. A change that
 * happened while disabled is delivered once it is enabled again, so a view kept mounted but
 * hidden catches up when it is shown.
 */
export function useOnWorkspaceChange(callback: () => void, enabled = true) {
  const version = useWorkspaceChange();
  const seen = useRef(version);
  const latest = useRef(callback);
  useEffect(() => {
    latest.current = callback;
  });
  useEffect(() => {
    if (!enabled) return;
    if (seen.current === version) return;
    seen.current = version;
    latest.current();
  }, [version, enabled]);
}
