import { Skeleton } from "@/components/ui/skeleton";

// Two title lengths per card, so a column reads as cards rather than stripes.
const cards: Record<string, string[][]> = {
  Todo: [["64%", "38%"], ["48%"], ["72%", "38%"]],
  "In progress": [["55%"], ["40%", "38%"]],
  "In review": [["52%", "38%"], ["64%"], ["48%", "38%"]],
  Done: [["72%"]],
};

/** Card-shaped placeholders for a column whose first page is still coming. */
export function BoardColumnSkeleton({ status }: { status: string }) {
  return (
    <div role="status">
      <span className="sr-only">Loading tickets…</span>
      <div className="board-skeleton" aria-hidden="true">
        {(cards[status] ?? cards.Done!).map((lines, card) => (
          <div className="board-skeleton-card" key={card}>
            <Skeleton className="h-2.5 w-14" />
            {lines.map((width, line) => (
              <Skeleton key={line} className="h-3" style={{ width }} />
            ))}
            <Skeleton className="h-2.5 w-18" />
          </div>
        ))}
      </div>
    </div>
  );
}
