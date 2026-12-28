import { useState, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { RailRow } from "./RailSection";

/**
 * A ticket's blockers. While some are open they come first, and two or more
 * finished ones fold into one row, so the list says what still has to happen.
 */
export function BlockerList<
  Row extends { reference: string; unresolved: boolean },
>({ rows, children }: { rows: Row[]; children: (row: Row) => ReactNode }) {
  const [doneOpen, setDoneOpen] = useState(false);
  const done = rows.filter((row) => !row.unresolved);
  const folds = done.length > 1 && done.length < rows.length;
  const item = (row: Row) => (
    <li key={row.reference} className="ticket-blocker-row">
      {children(row)}
    </li>
  );
  return (
    <ul className="ticket-blockers-list">
      {folds ? (
        <>
          {rows.filter((row) => row.unresolved).map(item)}
          <li className="ticket-blocker-row">
            <RailRow
              icon={
                <DesktopIcon
                  name={doneOpen ? "ChevronDown" : "ChevronRight"}
                  size={14}
                />
              }
              aria-expanded={doneOpen}
              onClick={() => setDoneOpen((open) => !open)}
            >
              {done.length} done
            </RailRow>
          </li>
          {doneOpen && done.map(item)}
        </>
      ) : (
        rows.map(item)
      )}
    </ul>
  );
}
