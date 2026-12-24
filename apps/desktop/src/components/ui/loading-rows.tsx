import { cn } from "cn";
import { Skeleton } from "@/components/ui/skeleton";
import "./loading-rows.css";

const WIDTHS = ["64%", "48%", "72%", "55%", "40%", "61%"];
const NARROW = ["34%", "26%", "42%"];
const SECOND = {
  side: ["38%", "46%", "30%"],
  wide: ["30%", "42%", "36%"],
  inbox: WIDTHS,
  plan: WIDTHS,
};

/**
 * Gray rows in the real row height of a page whose data is still coming, after
 * 300ms and six at most. `side` is a two-line list pane, `wide` a page of rows
 * with a cover square, `inbox` an Inbox row and `plan` a Plan row. A read that
 * failed is a `FailureState` instead.
 */
export function LoadingRows({
  kind,
  count = 6,
  label = "Loading",
  className,
}: {
  kind: keyof typeof SECOND;
  count?: number;
  label?: string;
  className?: string;
}) {
  return (
    <div
      role="status"
      aria-label={label}
      className={cn("ui-loading-rows", className)}
      data-kind={kind}
    >
      <span className="sr-only">{label}</span>
      {WIDTHS.slice(0, Math.min(count, 6)).map((width, index) => {
        const second = SECOND[kind][index % SECOND[kind].length];
        return (
          <div className="ui-loading-row" aria-hidden="true" key={index}>
            {kind === "side" && (
              <>
                <Skeleton className="h-3" style={{ width }} />
                <Skeleton className="h-2.5" style={{ width: second }} />
              </>
            )}
            {(kind === "wide" || kind === "inbox") && (
              <>
                <Skeleton
                  className={cn(
                    "shrink-0",
                    kind === "wide" ? "size-6" : "size-5",
                  )}
                />
                <div className="ui-loading-row-text">
                  <Skeleton
                    className="h-3"
                    style={{
                      width: kind === "wide" ? width : NARROW[index % 3],
                    }}
                  />
                  <Skeleton className="h-2.5" style={{ width: second }} />
                </div>
              </>
            )}
            {kind === "plan" && (
              <>
                <Skeleton
                  className="h-3.5"
                  style={{ width: NARROW[index % 3] }}
                />
                <Skeleton className="h-3" style={{ width }} />
                <Skeleton className="h-1.25 w-full" />
              </>
            )}
          </div>
        );
      })}
    </div>
  );
}
