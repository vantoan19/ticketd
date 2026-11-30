import { Button } from "@/components/ui/button";
import { Reference } from "@/components/ui/reference";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Tooltip } from "@/components/ui/tooltip";
import type { TicketTagMovePreview } from "@/lib/api/ticket-tag-moves";
import "./ticket-tag-move.css";

export function TicketTagMoveChoices({
  preview,
  movingTag,
  selected,
  disabled,
  onChange,
}: {
  preview: TicketTagMovePreview;
  movingTag: { id: string; name: string } | undefined;
  selected: Record<string, string>;
  disabled: boolean;
  onChange: (choices: Record<string, string>) => void;
}) {
  const { conflicts, destination_name: destination } = preview;
  const keepMoving =
    movingTag &&
    conflicts.every(({ candidates }) =>
      candidates.some(({ id }) => id === movingTag.id),
    );
  const keepCurrent =
    movingTag &&
    conflicts.every(
      ({ candidates }) =>
        candidates.length === 2 &&
        candidates.some(({ id }) => id === movingTag.id),
    );

  if (!conflicts.length) {
    return <p role="status">This move is ready to apply.</p>;
  }
  return (
    <div className="flex flex-col gap-2">
      {movingTag && (keepMoving || keepCurrent) && (
        <div className="flex flex-wrap items-center justify-end gap-1">
          <span className="text-xs leading-5 text-muted-foreground">
            For all {conflicts.length}
          </span>
          {keepMoving && (
            <Button
              type="button"
              size="xs"
              variant="ghost"
              className="min-w-0 max-w-full"
              disabled={disabled}
              onClick={() =>
                onChange(
                  Object.fromEntries(
                    conflicts.map(({ reference }) => [reference, movingTag.id]),
                  ),
                )
              }
            >
              <span className="truncate">Keep {movingTag.name}</span>
            </Button>
          )}
          {keepCurrent && (
            <Button
              type="button"
              size="xs"
              variant="ghost"
              className="min-w-0 max-w-full"
              disabled={disabled}
              onClick={() =>
                onChange(
                  Object.fromEntries(
                    conflicts.map(({ reference, candidates }) => [
                      reference,
                      candidates.find(({ id }) => id !== movingTag.id)?.id ??
                        "",
                    ]),
                  ),
                )
              }
            >
              <span className="truncate">
                Keep their current {destination.toLowerCase()}
              </span>
            </Button>
          )}
        </div>
      )}
      <ul className="rounded-(--radius-panel) shadow-(--shadow-border-base)">
        {conflicts.map(
          ({ reference, title, trashed, collection, candidates }) => {
            const ordered = movingTag
              ? [...candidates].sort(
                  (a, b) =>
                    Number(b.id === movingTag.id) -
                    Number(a.id === movingTag.id),
                )
              : candidates;
            return (
              <li
                key={reference}
                className="ticket-tag-review-row grid min-h-12 items-center gap-x-3 gap-y-2 px-4 py-2"
              >
                <span className="truncate">
                  {collection === "tickets" ? (
                    <Reference>{reference}</Reference>
                  ) : (
                    <span className="text-xs text-muted-foreground">
                      {collection === "documents" ? "Document" : "File"}
                    </span>
                  )}
                </span>
                <div className="flex min-w-0 items-center gap-1.5">
                  <Tooltip content={title} overflowOnly>
                    <span className="truncate text-sm">{title}</span>
                  </Tooltip>
                  {trashed && (
                    <span className="shrink-0 text-xs text-muted-foreground">
                      {collection === "files" ? "In Quarantine" : "In Trash"}
                    </span>
                  )}
                </div>
                <SegmentedControl
                  className={
                    ordered.length > 2
                      ? "col-span-full h-auto w-full grid-flow-row grid-cols-2 sm:grid-cols-3"
                      : "col-span-full w-full sm:col-span-1"
                  }
                  aria-label={
                    collection === "tickets" ? `${reference} ${title}` : title
                  }
                  value={selected[reference] ?? ""}
                  options={ordered.map(({ id, name }) => ({
                    value: id,
                    label: name,
                    title: name,
                    disabled,
                  }))}
                  onValueChange={(id) =>
                    onChange({ ...selected, [reference]: id })
                  }
                />
              </li>
            );
          },
        )}
      </ul>
    </div>
  );
}
