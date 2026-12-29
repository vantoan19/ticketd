import { useEffect, useRef, useState } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";

type PendingSend = {
  message: string;
  send: () => Promise<void>;
  onCancel?: () => void;
  onError: (reason: unknown) => void;
};

export function useTodaySend() {
  const line = useStatusLine();
  const current = useRef<PendingSend | null>(null);
  const mounted = useRef(false);
  const [pending, setPending] = useState(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  function schedule(action: PendingSend) {
    if (current.current) return false;
    current.current = action;
    setPending(true);
    function finish() {
      if (current.current !== action) return false;
      current.current = null;
      if (mounted.current) setPending(false);
      return true;
    }
    function cancel() {
      if (finish()) action.onCancel?.();
    }
    async function send() {
      if (current.current !== action) return;
      // Clearing the line on expiry must not undo an in-flight send.
      const sending = { ...action };
      current.current = sending;
      try {
        await action.send();
      } catch (reason) {
        action.onError(reason);
      } finally {
        if (current.current === sending) {
          current.current = null;
          if (mounted.current) setPending(false);
        }
      }
    }
    line.show({
      message: action.message,
      undo: cancel,
      keyboardUndo: true,
      deferred: { ms: 5_000, cancel, expire: () => void send() },
    });
    if (current.current === action) return true;
    action.onError(new Error("There is already a message waiting to send."));
    return false;
  }
  return { pending, schedule };
}
