import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useSteady } from "@/lib/steady";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  workspaceClient,
  type DailyRestorePointStatus,
} from "@/lib/api/workspace";
import {
  RestorePointsContext,
  type RestorePointListing,
} from "./restore-points";

const RECONCILE_DAILY_STATUS_MS = 5_000;
const RECONCILE_IDLE_DAILY_STATUS_MS = 60_000;

export function RestorePointsProvider({ children }: { children: ReactNode }) {
  const [listing, setListing] = useState<RestorePointListing>({
    status: "loading",
  });
  const reads = useRef(0);
  const saving = useRef(false);
  const [manual, setManual] = useState(false);
  const [daily, setDaily] = useState(false);
  const [saveFailure, setSaveFailure] = useState<FailureDescription | null>(
    null,
  );
  const [dailyFailure, setDailyFailure] = useState<FailureDescription | null>(
    null,
  );
  const [message, setMessage] = useState("");
  const refresh = useCallback(async (showLoading = false) => {
    const read = ++reads.current;
    if (showLoading) setListing({ status: "loading" });
    try {
      const list = await workspaceClient.restorePoints();
      if (read === reads.current) setListing({ status: "ready", list });
    } catch (reason) {
      const failure = describeFailure(reason, "list the restore points");
      if (read === reads.current)
        setListing((previous) => ({
          status: "failed",
          failure,
          list: previous.list,
        }));
    }
  }, []);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let active = true;
    let revision = -1;
    let stop: (() => void) | undefined;
    let retry: number | undefined;
    let reading = false;
    let running = false;
    let snapshotUnavailable = false;

    function scheduleReconciliation() {
      if (!active || reading) return;
      window.clearTimeout(retry);
      // Even an idle listener can miss a whole run. The fallback only reads
      // the desktop's in-memory status unless the revision changes.
      const delay =
        !stop || snapshotUnavailable || running
          ? RECONCILE_DAILY_STATUS_MS
          : RECONCILE_IDLE_DAILY_STATUS_MS;
      retry = window.setTimeout(() => void reconcile(), delay);
    }

    function changed(next: DailyRestorePointStatus) {
      if (!active || next.revision <= revision) return;
      revision = next.revision;
      running = next.running;
      setDaily(running);
      setDailyFailure(
        next.failure
          ? describeFailure(next.failure, "save the daily restore point")
          : null,
      );
      if (!running) void refresh();
      scheduleReconciliation();
    }

    async function reconcile() {
      reading = true;
      try {
        // Subscribe first and always read the snapshot. If a subscription
        // fails, the snapshot still reflects the job while we retry listening.
        if (!stop) {
          const unlisten = await workspaceClient
            .listenDailyRestorePoint(changed)
            .catch(() => undefined);
          if (!active) return unlisten?.();
          stop = unlisten;
        }
        const next = await workspaceClient
          .dailyRestorePointStatus()
          .catch(() => undefined);
        if (!active) return;
        if (!next && revision === -1 && !snapshotUnavailable) void refresh();
        snapshotUnavailable = !next;
        if (next) changed(next);
      } finally {
        reading = false;
        scheduleReconciliation();
      }
    }

    void reconcile();
    return () => {
      active = false;
      window.clearTimeout(retry);
      stop?.();
    };
  }, [refresh]);

  const save = useSteady(async () => {
    if (saving.current || daily) return;
    saving.current = true;
    setManual(true);
    setSaveFailure(null);
    setMessage("");
    try {
      const saved = await workspaceClient.saveRestorePoint();
      if (saved.problem !== null)
        setSaveFailure(
          describeFailure(new Error(saved.problem), "save a restore point"),
        );
      else {
        setSaveFailure(null);
        setMessage("Restore point saved.");
      }
      await refresh();
    } catch (reason) {
      setSaveFailure(describeFailure(reason, "save a restore point"));
    } finally {
      saving.current = false;
      setManual(false);
    }
  });

  const busy = manual || daily;
  const value = useMemo(
    () => ({
      listing,
      busy,
      saveFailure,
      dailyFailure,
      message,
      save,
      refresh,
    }),
    [listing, busy, saveFailure, dailyFailure, message, save, refresh],
  );

  return <RestorePointsContext value={value}>{children}</RestorePointsContext>;
}
