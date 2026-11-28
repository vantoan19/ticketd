import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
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
    let timer: number | undefined;
    let checking = false;
    const reconcile = () => {
      if (checking) return;
      checking = true;
      void workspaceClient
        .dailyRestorePointStatus()
        .then(changed)
        .catch(() => {})
        .finally(() => {
          checking = false;
        });
    };
    function changed(next: DailyRestorePointStatus) {
      if (!active || next.revision <= revision) return;
      revision = next.revision;
      setDaily(next.running);
      setSaveFailure(
        next.failure
          ? describeFailure(next.failure, "save a restore point")
          : null,
      );
      if (next.running) {
        // Recover if the desktop recorded completion but the event was lost.
        timer ??= window.setInterval(reconcile, 5_000);
      } else {
        window.clearInterval(timer);
        timer = undefined;
        void refresh();
      }
    }
    // Subscribe first so the snapshot cannot miss a new run or overwrite an
    // event. The initial snapshot also loads the closed sidebar's backup status.
    void workspaceClient
      .listenDailyRestorePoint(changed)
      .then((unlisten) => {
        if (!active) return unlisten();
        stop = unlisten;
        return workspaceClient.dailyRestorePointStatus().then(changed);
      })
      .catch(() => {
        if (active) void refresh();
      });
    return () => {
      active = false;
      window.clearInterval(timer);
      stop?.();
    };
  }, [refresh]);

  async function save() {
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
  }

  return (
    <RestorePointsContext
      value={{
        listing,
        busy: manual || daily,
        saveFailure,
        message,
        save,
        refresh,
      }}
    >
      {children}
    </RestorePointsContext>
  );
}
