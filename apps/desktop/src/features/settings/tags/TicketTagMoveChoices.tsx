import { Button } from "@/components/ui/button";
import { Reference } from "@/components/ui/reference";
import { SegmentedControl } from "@/components/ui/segmented-control";
import type { TicketTagMovePreview } from "@/lib/api/ticket-tag-moves";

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
  const common =
    conflicts[0]?.candidates.filter((candidate) =>
      conflicts.every((ticket) =>
        ticket.candidates.some((tag) => tag.id === candidate.id),
      ),
    ) ?? [];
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
      {conflicts.length > 1 && (common.length > 0 || keepCurrent) && (
        <div className="flex flex-wrap items-center justify-end gap-1">
          <span className="text-xs text-muted-foreground">
            For all {conflicts.length}
          </span>
          {common
            .filter(
              (candidate) => !keepCurrent || candidate.id === movingTag.id,
            )
            .map((candidate) => (
              <Button
                key={candidate.id}
                type="button"
                size="sm"
                variant="ghost"
                disabled={disabled}
                onClick={() =>
                  onChange(
                    Object.fromEntries(
                      conflicts.map(({ reference }) => [
                        reference,
                        candidate.id,
                      ]),
                    ),
                  )
                }
              >
                Keep {candidate.name}
              </Button>
            ))}
          {keepCurrent && (
            <Button
              type="button"
              size="sm"
              variant="ghost"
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
              Keep their current {destination.toLowerCase()}
            </Button>
          )}
        </div>
      )}
      <ul className="rounded-(--radius-panel) shadow-(--shadow-border-base)">
        {conflicts.map(({ reference, title, trashed, candidates }) => {
          const ordered = movingTag
            ? [...candidates].sort(
                (a, b) =>
                  Number(b.id === movingTag.id) - Number(a.id === movingTag.id),
              )
            : candidates;
          return (
            <li
              key={reference}
              className="grid min-h-12 grid-cols-[4rem_minmax(0,1fr)] items-center gap-x-3 gap-y-2 px-4 py-2 shadow-[inset_0_1px_0_var(--group-hairline)] first:shadow-none sm:grid-cols-[4rem_minmax(0,1fr)_15rem]"
            >
              <Reference className="truncate">{reference}</Reference>
              <div className="flex min-w-0 items-center gap-1.5">
                <span className="truncate text-sm" title={title}>
                  {title}
                </span>
                {trashed && (
                  <span className="shrink-0 text-xs text-muted-foreground">
                    In Trash
                  </span>
                )}
              </div>
              <SegmentedControl
                className={
                  ordered.length > 2
                    ? "col-span-full h-auto w-full grid-flow-row grid-cols-2 sm:grid-cols-3"
                    : "col-span-full w-full sm:col-span-1"
                }
                aria-label={`${reference} ${title}`}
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
        })}
      </ul>
    </div>
  );
}
