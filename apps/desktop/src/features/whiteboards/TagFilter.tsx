import { Button } from "@/components/ui/button";
import { FilterChip } from "@/components/ui/badge";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import "@/features/tickets/ticket-filters.css";
import { compactAgo } from "@/lib/format";
import { skip, useRead } from "@/lib/workspace-reads";
import { noteTagsRead, taggedNotesRead, type TaggedNote } from "./note-tags";
import { TagChips } from "./NoteTags";
import { plainText } from "./board-card";
import "./note-tags.css";

/** The header's tag filter: the tags those notes use. */
export function TagFilterButton({
  notes,
  on,
  onChange,
}: {
  /** The open board's notes; in the gallery, every note that shows. */
  notes?: readonly { tags?: string[] | undefined }[] | undefined;
  on: readonly string[];
  onChange: (on: string[]) => void;
}) {
  const tags = useRead(noteTagsRead, null);
  const used = new Set(notes?.flatMap((note) => note.tags ?? []));
  const offered = (tags.value ?? []).filter(
    (tag) => on.includes(tag.name) || (notes ? used.has(tag.name) : tag.used),
  );
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton
          label="Filter by tag"
          tooltipLabel="Filter"
          aria-pressed={on.length > 0}
        >
          <DesktopIcon name="ListFilter" />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-50">
        {offered.length === 0 && (
          <p className="px-2 py-1.5 text-xs text-muted-foreground">
            No tagged notes
          </p>
        )}
        {offered.map(({ name }) => (
          <DropdownMenuCheckboxItem
            key={name}
            checked={on.includes(name)}
            onCheckedChange={(checked) =>
              onChange(
                checked ? [...on, name] : on.filter((each) => each !== name),
              )
            }
          >
            <DesktopIcon name="Tag" size={14} />
            {name}
          </DropdownMenuCheckboxItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** The filters in force, under the header. */
export function TagFilterLine({
  on,
  onChange,
  select,
}: {
  on: readonly string[];
  onChange: (on: string[]) => void;
  /** On a board: selects the matches. */
  select?: { count: number; run: () => void } | undefined;
}) {
  if (!on.length) return null;
  return (
    <div className="filter-chips" role="group" aria-label="Tag filters">
      {on.map((tag) => (
        <span data-filter-chip="" key={tag}>
          <FilterChip
            dimension="Tags"
            value={tag}
            removeLabel={`Remove tag filter ${tag}`}
            onRemove={() => onChange(on.filter((each) => each !== tag))}
          />
        </span>
      ))}
      <span className="filter-chips-tail">
        {select && (
          <Button
            variant="ghost"
            size="compact"
            disabled={!select.count}
            onClick={select.run}
          >
            Select {select.count}
          </Button>
        )}
        <Button variant="ghost" size="compact" onClick={() => onChange([])}>
          Clear filters
        </Button>
      </span>
    </div>
  );
}

/** A note's first line, without its heading or list marks. */
const firstLine = (body: string) =>
  body
    .split("\n")
    .find((line) => line.trim() && !/^\s*!\[.*\)\s*$/.test(line))
    ?.replace(/^#{1,3}\s+|^[-*]\s+/, "") ?? "";

/** The gallery under a tag filter: the matching notes of every board. */
export function TaggedRows({
  tags,
  onOpen,
  onClear,
}: {
  tags: readonly string[];
  onOpen: (note: TaggedNote["note"]) => void;
  onClear: () => void;
}) {
  const found = useRead(
    taggedNotesRead,
    tags.length ? JSON.stringify(tags) : skip,
  );
  if (found.value === undefined)
    return found.failure ? (
      <FailureState
        failure={found.failure}
        onRetry={() => void found.retry()}
      />
    ) : null;
  if (!found.value.length)
    return (
      <div className="wb-rows-none">
        <EmptyState
          title={
            tags.length === 1
              ? "No notes with this tag"
              : "No notes with all of these tags"
          }
          description="Notes in Trash aren’t counted."
          action={
            <Button variant="outline" size="compact" onClick={onClear}>
              Clear filters
            </Button>
          }
        />
      </div>
    );
  return (
    <div className="wb-rows">
      <h2>
        Notes <span>{found.value.length}</span>
      </h2>
      {found.value.map(({ note, board, changed_at }) => {
        const ago = compactAgo(changed_at);
        return (
          <button
            type="button"
            className="wb-row"
            key={note.id}
            onClick={() => onOpen(note)}
          >
            <DesktopIcon name="Note" size={14} />
            <span className="wb-row-text">
              {plainText(firstLine(note.body))}
            </span>
            <TagChips tags={note.tags} />
            <span className="wb-row-board">{board}</span>
            <time dateTime={changed_at}>{ago === "now" ? "Now" : ago}</time>
          </button>
        );
      })}
    </div>
  );
}
