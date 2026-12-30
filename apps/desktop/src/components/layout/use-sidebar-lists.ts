import { useCallback, useEffect, useMemo, useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { readWorkspaceId } from "@/lib/api/workspace-id";
import {
  loadPreferences,
  setSidebarPin,
  usePreferences,
  type SidebarListKind,
} from "@/lib/preferences";
import { useWorkspaceScope } from "@/lib/workspace-change";

function enterWorkspace(scope: symbol) {
  return {
    scope,
    opened: loadPreferences().sidebarOpened,
    revealed: new Map<SidebarListKind, string | null>(),
  };
}

/** A Workspace visit outlives the sidebar's rail, sheet and Settings. */
export function useSidebarLists(replacing = false) {
  const scope = useWorkspaceScope();
  const { sidebarPins } = usePreferences();
  const [visit, setVisit] = useState(() => enterWorkspace(scope));
  if (visit.scope !== scope) setVisit(enterWorkspace(scope));

  const [attempt, setAttempt] = useState(0);
  const [owner, setOwner] = useState<{
    scope: symbol;
    id?: string;
    failure?: FailureDescription;
  }>();
  const retry = useCallback(() => setAttempt((value) => value + 1), []);
  useEffect(() => {
    let current = true;
    // This ID changes on replacement, so ordinary Workspace writes need no read.
    void readWorkspaceId().then(
      (id) => {
        if (current) setOwner({ scope, id });
      },
      (reason: unknown) => {
        if (current) {
          setOwner({
            scope,
            failure: describeFailure(reason, "load sidebar pins"),
          });
        }
      },
    );
    return () => {
      current = false;
    };
  }, [scope, attempt]);

  // Settings can close before the replacement has caught up with the change token.
  const activeOwner = !replacing && owner?.scope === scope ? owner : undefined;
  const workspaceId = activeOwner?.id;
  const ownerFailure = activeOwner?.failure;
  const pins = workspaceId ? sidebarPins[workspaceId] : undefined;
  const reveal = useCallback(
    (kind: SidebarListKind, selected: string | null) => {
      setVisit((current) => ({
        ...current,
        revealed: new Map(current.revealed).set(kind, selected),
      }));
    },
    [],
  );
  const togglePin = useCallback(
    (kind: SidebarListKind, id: string, pinned: boolean) =>
      !!workspaceId && setSidebarPin(workspaceId, kind, id, pinned),
    [workspaceId],
  );
  return useMemo(
    () => ({
      opened: visit.opened,
      revealed: visit.revealed,
      reveal,
      // Keep the row that was already visible above the disclosure point.
      selectionForOrder: (kind: SidebarListKind, selected: string | null) =>
        visit.revealed.has(kind)
          ? (visit.revealed.get(kind) ?? null)
          : selected,
      pins,
      workspaceId,
      ownerFailure,
      retry,
      togglePin,
    }),
    [visit, reveal, pins, workspaceId, ownerFailure, retry, togglePin],
  );
}

export type SidebarLists = ReturnType<typeof useSidebarLists>;

export type SidebarListRead = {
  known: boolean;
  failure: FailureDescription | null;
  retry: () => void | Promise<void>;
};

export function sidebarListRead(
  lists: SidebarLists,
  read: SidebarListRead,
): SidebarListRead {
  return lists.workspaceId
    ? read
    : { known: false, failure: lists.ownerFailure ?? null, retry: lists.retry };
}
