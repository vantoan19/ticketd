/**
 * The one line above the field. Every ticket that has something to say there
 * draws it with this, and FieldSlot chooses which one stands.
 */
import type { ReactNode } from "react";

export function FieldLine({
  mark,
  children,
  actions,
  wrap,
  short,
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
}) {
  return (
    <div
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
