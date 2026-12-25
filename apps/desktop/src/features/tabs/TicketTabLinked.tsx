import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useState, type ReactNode } from "react";

/**
 * Linked tickets in a Tab (Design v4 `recordlink`): one plain line, "2 linked
 * tickets" with Show on the right. Show opens the full Linked section below.
 * With no links the Linked section renders as it does on the page.
 */
export function TicketTabLinked({
  count,
  children,
}: {
  count: number;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  if (count === 0) return <>{children}</>;
  return (
    <>
      <button
        type="button"
        className="ticket-tab-linked"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <DesktopIcon name="Link2" size="inherit" />
        <span>
          {count} linked {count === 1 ? "ticket" : "tickets"}
        </span>
        <span className="ticket-tab-linked-action">
          {open ? "Hide" : "Show"}
        </span>
      </button>
      {/* Mounted while hidden: the Linked section keeps its own reads and refs. */}
      <div hidden={!open}>{children}</div>
    </>
  );
}
