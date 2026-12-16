import { useRef, useState } from "react";

// Keep the closing form intact until Radix releases it. Escape only dismisses
// the overlay. The opener can regain focus before a submitted action commits.
export function useExampleDialog() {
  const [open, setOpen] = useState(false);
  const pending = useRef<(() => void) | null>(null);
  function onExitComplete() {
    const finish = pending.current;
    pending.current = null;
    finish?.();
  }
  function show() {
    if (pending.current) return false;
    setOpen(true);
    return true;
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
