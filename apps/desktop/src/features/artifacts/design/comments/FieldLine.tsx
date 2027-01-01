/**
 * The one line above the field. Every ticket that has something to say there
 * draws it with this, and FieldSlot chooses which one stands.
 */
import type { HTMLAttributes, ReactNode } from "react";

export function FieldLine({
  mark,
  children,
  actions,
  wrap,
  short,
  hold,
}: {
  /** A harness's mark, an Agent's face or an icon. */
  mark?: ReactNode;
  /** The words and their links, in one line. */
  children: ReactNode;
  /** At most two, at the end of the line. */
  actions?: ReactNode;
  /** The words may take a second line: they say what to do. */
  wrap?: boolean;
  /** Only as wide as what it says, with its words cut short. */
  short?: boolean;
  /** What keeps a line that leaves by itself while somebody is at it. */
  hold?: HTMLAttributes<HTMLDivElement>;
}) {
  return (
    <div
      {...hold}
      role="status"
      className="design-line"
      data-wrap={wrap || undefined}
      data-short={short || undefined}
    >
      {mark}
      <p>{children}</p>
      {actions && <span>{actions}</span>}
    </div>
  );
}

/**
 * Marks what only the person can settle: it stands before their unsaved edits by
 * hand, and with `first` (a question of the Agent) before a failed Send too.
 */
export function NeedsYou({
  children,
}: {
  first?: boolean;
  children: ReactNode;
}) {
  return children;
}
