import { useLayoutEffect, useRef } from "react";
import { Circle } from "@/lib/icons";
import { statusIcons } from "./status-icons";
import type { TicketTagColor } from "@/lib/api/ticket-tag-groups";

// The colors a status kind already has keep their icon token; the rest are tags'.
const iconColor: Partial<Record<TicketTagColor, string>> = {
  neutral: "var(--muted-foreground)",
  yellow: "var(--icon-progress)",
  green: "var(--icon-positive)",
  purple: "var(--icon-review)",
};

/**
 * The icon for a ticket status. `status` is the kind, which decides the shape;
 * `color` replaces the kind's own color. Named by the status unless it sits
 * beside the status word.
 */
export function StatusIcon({
  status,
  color,
  own,
  size = 16,
  className,
  decorative = false,
}: {
  status: string;
  color?: TicketTagColor | undefined;
  /** The Project status the ticket shows: its color and its word. */
  own?: { name: string; color: string } | null | undefined;
  size?: number;
  className?: string;
  decorative?: boolean;
}) {
  color ??= own?.color as TicketTagColor | undefined;
  const element = useRef<SVGSVGElement>(null);
  const previousStatus = useRef(status);
  useLayoutEffect(() => {
    // Initial lists and historical events stay still; only a changed status sweeps.
    if (previousStatus.current !== status) {
      const sweep: Record<string, number> = {
        "In progress": 180,
        "In review": 270,
        Done: 360,
      };
      const from = sweep[previousStatus.current] ?? 0;
      element.current?.style.setProperty("--status-from", `${from}deg`);
      element.current?.classList.add("is-changing");
      previousStatus.current = status;
    }
  }, [status]);
  const Icon = statusIcons[status] ?? Circle;
  const tint = color && {
    "data-color": color,
    // Inline, so it wins over every place that colors a status by kind.
    style: { color: iconColor[color] ?? `var(--tag-${color}-mark)` },
  };
  return decorative ? (
    <Icon
      ref={element}
      aria-hidden="true"
      size={size}
      className={className}
      {...tint}
    />
  ) : (
    <Icon
      ref={element}
      role="img"
      aria-label={own?.name ?? status}
      size={size}
      className={className}
      {...tint}
    />
  );
}
