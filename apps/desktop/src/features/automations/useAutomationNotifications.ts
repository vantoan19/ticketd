import { useEffect, useRef } from "react";
import { onAction } from "@tauri-apps/plugin-notification";
import { g } from "@/lib/wire-guard";

/** What a Notify me notification carries, set where the desktop shows it. */
const targetSchema = g.object({
  opens: g.enum(["ticket", "run"]),
  ticket_reference: g.string().nullable(),
  run_id: g.string(),
});

/**
 * Opens what a Notify me notification points to when the person clicks it: the
 * ticket, or the run. The desktop shows these notifications itself and brings
 * the window back on a click; this only navigates.
 */
export function useAutomationNotifications(
  openTicket: (reference: string) => void,
  /** The page's run navigation (`RunNavigation`), which takes a run's id. */
  openRun: (runId: string) => void,
) {
  const open = useRef({ openTicket, openRun });
  useEffect(() => {
    open.current = { openTicket, openRun };
  });
  useEffect(() => {
    let active = true;
    let stop: (() => void) | undefined;
    onAction((event) => {
      if (event.actionId !== "tap") return;
      const parsed = targetSchema.safeParse(
        event.notification?.extra?.automation,
      );
      if (!parsed.success) return;
      const target = parsed.data;
      if (target.opens === "ticket" && target.ticket_reference)
        open.current.openTicket(target.ticket_reference);
      else open.current.openRun(target.run_id);
    }).then(
      (listener) => {
        const unregister = () => void listener.unregister().catch(() => {});
        if (active) stop = unregister;
        else unregister();
      },
      // Without a listener the notifications still appear; a click opens nothing.
      () => {},
    );
    return () => {
      active = false;
      stop?.();
    };
  }, []);
}
