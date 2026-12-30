import { useCallback, useEffect, useState } from "react";
import { useTerminalClient } from "@/lib/api/terminal";
import type { MainObjectOwner } from "./owner-tabs";
import { subscribeAnyOwnerTerminals } from "./terminal/use-owner-terminals";

/**
 * App-wide count of running Terminals per owner, as a predicate for the
 * "terminal running" dot on each owner's Tabs button.
 */
export function useRunningTerminalOwners(): (
  owner: MainObjectOwner,
) => boolean {
  const terminalClient = useTerminalClient();
  const [runningByOwner, setRunningByOwner] = useState<Record<string, number>>(
    {},
  );
  useEffect(() => {
    let active = true;
    const keyOf = (owner: { kind: string; id: string }) =>
      `${owner.kind}:${owner.id}`;

    void terminalClient.list(null).then(
      (items) => {
        if (!active || !Array.isArray(items)) return;
        const next: Record<string, number> = {};
        for (const item of items) {
          if (item.status.kind !== "running") continue;
          const key = keyOf(item.owner);
          next[key] = (next[key] ?? 0) + 1;
        }
        setRunningByOwner(next);
      },
      () => {},
    );

    const unsubscribe = subscribeAnyOwnerTerminals((owner) => {
      const key = keyOf(owner);
      void terminalClient.list(owner).then(
        (items) => {
          if (!active || !Array.isArray(items)) return;
          const count = items.reduce(
            (sum, item) => sum + (item.status.kind === "running" ? 1 : 0),
            0,
          );
          setRunningByOwner((previous) => {
            if ((previous[key] ?? 0) === count) return previous;
            const copy = { ...previous };
            if (count === 0) delete copy[key];
            else copy[key] = count;
            return copy;
          });
        },
        () => {},
      );
    });
    return () => {
      active = false;
      unsubscribe();
    };
  }, [terminalClient]);

  return useCallback(
    (owner) => (runningByOwner[`${owner.kind}:${owner.id}`] ?? 0) > 0,
    [runningByOwner],
  );
}
