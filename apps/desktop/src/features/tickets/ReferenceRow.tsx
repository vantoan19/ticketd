import { m } from "motion/react";
import { arrival, departure, glide } from "@/components/ui/row-motion";
import type { MouseEvent, ReactNode } from "react";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { Reference } from "@/components/ui/reference";
import { Tooltip } from "@/components/ui/tooltip";
import { StatusIcon } from "./StatusIcon";

/**
 * A linked ticket (P12 ReferenceRow), built for Subtickets and the rail's
 * Relationships. The whole row opens the ticket.
 *
 * - `list` (the reading column): one 36px line, [status icon] [reference]
 *   [title, cut with a tooltip] [caption] [action].
 * - `rail`: one compact line with the status icon, reference, clipped title
 *   and action. The status icon still carries its accessible label.
 *
 * `action` (a remove IconButton) sits in a reserved slot, revealed on hover
 * and focus, always visible on touch.
 */
export function ReferenceRow({
  reference,
  title,
  status,
  own,
  caption,
  statusLabel,
  density,
  onOpen,
  action,
  kind,
  animated = false,
  layoutDependency,
  menu,
}: {
  reference: string;
  title: string;
  status: string;
  /** The status's name and color in its Project. */
  own?: { name: string; color: string } | undefined;
  /** The trailing 12px words: the status, "not done", "in Trash". */
  caption: string;
  /** The status icon's accessible name, when it says more than the status. */
  statusLabel?: string;
  density: "list" | "rail";
  onOpen: (event?: MouseEvent<HTMLButtonElement>) => void;
  action?: ReactNode;
  /** The relationship the row stands for, for styling and tests. */
  kind?: string;
  /** Fades up when it arrives, fades out when it leaves and glides when a
   *  neighbour does; the list puts its rows in a `Presence`. */
  animated?: boolean;
  /** Changes when the list's order does, so the row is measured then only. */
  layoutDependency?: string;
  /** The row's right-click menu rows, built while it is open. */
  menu?: { label: string; rows: () => ReactNode };
}) {
  const item = (
    <m.li
      className="reference-row"
      {...(animated && {
        ...arrival(),
        ...departure(),
        ...glide(layoutDependency),
      })}
      data-density={density}
      data-kind={kind}
      data-reference={reference}
      data-action={action ? "" : undefined}
    >
      <span
        className="reference-row-icon"
        role="img"
        aria-label={statusLabel ?? own?.name ?? status}
      >
        <StatusIcon status={status} own={own} size={16} decorative />
      </span>
      <Reference>{reference}</Reference>
      <Tooltip content={title} overflowOnly side="top">
        <button type="button" className="reference-row-title" onClick={onOpen}>
          {title}
        </button>
      </Tooltip>
      <span className="reference-row-caption" aria-hidden="true">
        {caption}
      </span>
      {action && <span className="reference-row-action">{action}</span>}
    </m.li>
  );
  return menu ? (
    <ContextMenuTarget label={menu.label} menu={menu.rows}>
      {item}
    </ContextMenuTarget>
  ) : (
    item
  );
}
