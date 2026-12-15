import { useRef, useState } from "react";

// Keep the closing form intact until Radix releases it. Escape only dismisses
// the overlay. A new invocation can interrupt the previous exit animation.
export function useExampleDialog() {
  const [open, setOpen] = useState(false);
  const pending = useRef<(() => void) | null>(null);
  function onExitComplete() {
    const finish = pending.current;
    pending.current = null;
    finish?.();
  }
  function show() {
    onExitComplete();
    setOpen(true);
  }
  function close(finish: () => void) {
    pending.current = finish;
    setOpen(false);
  }
  return {
    show,
    close,
    dialog: {
      open,
      onOpenChange: (next: boolean) => (next ? show() : setOpen(false)),
      onExitComplete,
    },
  };
}
