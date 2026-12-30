import { useEffect, useRef, useState } from "react";
import { lazyView } from "@/app/lazy-view";
import { windowClient } from "@/lib/api/window";
import { syncApi } from "@/lib/sync-api";
import type { ExitState } from "./ExitDialogModal";
import { pendingCount, useSyncStatus } from "./sync-status";

const LazyExitDialogModal = lazyView(() =>
  import("./ExitDialogModal").then((module) => module.ExitDialogModal),
);

/**
 * Closing the window while changes are still uploading: the core gets up to 10
 * seconds to finish, and the app closes once nothing is left. If work is left
 * when the time is up, the dialog stays so that what did not upload is seen
 * before quitting.
 */
export function ExitDialog() {
  const { status, refresh } = useSyncStatus();
  const [exit, setExit] = useState<ExitState | null>(null);
  // Counts close requests, so a flush the person walked away from cannot quit the app.
  const attempt = useRef(0);
  const latest = useRef(refresh);
  useEffect(() => {
    latest.current = refresh;
  });
  useEffect(
    () =>
      windowClient.guardClose(() => {
        const current = ++attempt.current;
        void latest
          .current()
          .then(async (now) => {
            const pending = now.pending_uploads;
            const total = pendingCount(now);
            if (now.connection !== "connected" || total === 0)
              return windowClient.quit();
            void LazyExitDialogModal.preload().catch(() => {});
            setExit({ phase: "finishing", total, count: total, pending });
            const left = await syncApi
              .flushOnExit()
              .then((report) => ({
                pending: report.pending,
                count: report.pending_total ?? report.pending.length,
              }))
              // Unknown is not uploaded: show what was pending.
              .catch(() => ({ pending, count: total }));
            if (current !== attempt.current) return;
            if (left.count === 0) return windowClient.quit();
            setExit({ phase: "unfinished", ...left });
          })
          // Sync cannot be asked, so there is nothing to wait for.
          .catch(() => windowClient.quit());
      }),
    [],
  );
  if (!exit) return null;
  return (
    <LazyExitDialogModal
      exit={exit}
      status={status}
      onKeepOpen={() => {
        attempt.current += 1;
        setExit(null);
      }}
      onQuit={() => void windowClient.quit()}
    />
  );
}
