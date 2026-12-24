import { m } from "motion/react";
import { Skeleton } from "@/components/ui/skeleton";
import { Presence } from "@/components/ui/motion";
import { arrival, rowTokens } from "@/components/ui/row-motion";
import "./ticket-list.css";

function SkeletonRowContent({
  index,
  detailed,
  immediate = false,
}: {
  index: number;
  detailed: boolean;
  immediate?: boolean;
}) {
  const skeletonProps = immediate ? { immediate: true } : {};
  return (
    <>
      <span className="ticket-select" />
      <span className="ticket-row" data-rows={detailed ? "detailed" : "simple"}>
        <span className="ticket-skeleton-icon">
          <Skeleton className="size-full" {...skeletonProps} />
        </span>
        <Skeleton className="h-3 w-11 self-center" {...skeletonProps} />
        <Skeleton
          className="h-3.5 self-center"
          {...skeletonProps}
          style={{ width: `${55 + ((index * 17) % 35)}%` }}
        />
        {detailed && (
          <span className="ticket-row-update">
            <Skeleton className="h-2.5 w-24" {...skeletonProps} />
          </span>
        )}
      </span>
    </>
  );
}

/**
 * Row-shaped placeholders retain the chosen ledger density. Mounted after the
 * shared 300 ms waiting delay, they fade up from a soft blur, a short step
 * apart (DESIGN.md section 12); on cold start from Frame 1 (`continuous`),
 * they stay visible without fading up from opacity 0.
 */
export function TicketRowsSkeleton({
  count = 6,
  detailed = false,
  continuous = false,
}: {
  count?: number;
  detailed?: boolean;
  continuous?: boolean;
}) {
  const tokens = rowTokens();
  return (
    <div role="status" aria-label="Loading tickets">
      <span className="sr-only">Loading tickets…</span>
      <ul className="ticket-rows" data-loading="" aria-hidden="true">
        {continuous ? (
          Array.from({ length: count }, (_, index) => (
            <li key={index}>
              <SkeletonRowContent index={index} detailed={detailed} immediate />
            </li>
          ))
        ) : (
          /* The pane's own Presence says `initial={false}` for whatever mounts
              with it, which would show these rows at once, past the wait. This
              one lets them fade up. */
          <Presence initial>
            {Array.from({ length: count }, (_, index) => (
              // Placeholders never carry data-arrive: they are not page rows.
              <m.li key={index} {...arrival(index, { after: 0 }, tokens)}>
                <SkeletonRowContent index={index} detailed={detailed} />
              </m.li>
            ))}
          </Presence>
        )}
      </ul>
    </div>
  );
}
