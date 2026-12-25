import { cn } from "cn";
import { useWaitingImmediate } from "@/lib/waiting-context";
import "./patterns.css";

/**
 * A still placeholder in the final geometry of what is loading. It appears
 * only after 300ms, so a fast read never flashes it; size it with layout
 * classes (`h-3 w-24`). Announce loading once around a group of skeletons.
 * Inside a `WaitingGate` (where the 300ms delay already elapsed in JS),
 * `data-immediate` avoids a second CSS delay.
 */
function Skeleton({
  className,
  shape = "block",
  immediate,
  ...props
}: React.ComponentProps<"div"> & {
  shape?: "block" | "circle";
  immediate?: boolean;
}) {
  const waited = useWaitingImmediate();
  return (
    <div
      aria-hidden="true"
      data-slot="skeleton"
      data-shape={shape}
      data-immediate={(immediate ?? waited) ? "" : undefined}
      className={cn("ui-skeleton", className)}
      {...props}
    />
  );
}

export { Skeleton };
