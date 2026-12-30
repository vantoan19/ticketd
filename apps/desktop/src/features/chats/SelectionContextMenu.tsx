import { useEffect, useRef, useState } from "react";
import { lazyView } from "@/app/lazy-view";
import { readSelection } from "@/features/chats/selection-source";
import type { SelectionMenuRequest } from "@/features/chats/SelectionContextMenuHost";
import { newTicketBlockedReason } from "@/features/tickets/new-ticket-request";
import { setSelectionMenuHandler } from "@/lib/context-menu-policy";
import { snapshotSelection } from "@/lib/selection-highlight";

const LazySelectionContextMenuHost = lazyView(() =>
  import("@/features/chats/SelectionContextMenuHost").then(
    (module) => module.SelectionContextMenuHost,
  ),
);

/**
 * The right-click menu of selected read-only text (description, Document,
 * Activity update, Chat response): Copy, Copy as Markdown quote, Add to chat,
 * Create ticket from selection. Mounted once. It opens at the pointer through
 * the right-click policy's selection handler, over an invisible anchor, and as a ContextMenuTarget it
 * wears the same menu, and sets `body[data-ctx-open]` so the floating Add to
 * chat bar steps aside while it is open and returns when it closes.
 */
export function SelectionContextMenu() {
  const seq = useRef(0);
  const [request, setRequest] = useState<SelectionMenuRequest | null>(null);

  useEffect(() => {
    const open = (event: MouseEvent, text: string) => {
      const source = readSelection();
      const ranges = snapshotSelection();
      event.preventDefault();
      seq.current += 1;
      setRequest({
        seq: seq.current,
        text,
        link: source?.link ?? null,
        project: source?.project ?? null,
        selection: source,
        blocked: newTicketBlockedReason(),
        ranges,
        clientX: event.clientX,
        clientY: event.clientY,
      });
    };
    // The shell guard and every ContextMenuTarget route a right-click on
    // selected read-only text here (level 3 of the right-click order).
    setSelectionMenuHandler(open);
    return () => {
      setSelectionMenuHandler(null);
    };
  }, []);

  if (!request) return null;
  return <LazySelectionContextMenuHost request={request} />;
}
