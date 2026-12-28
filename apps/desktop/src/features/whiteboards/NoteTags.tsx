import { useState, type ReactElement } from "react";
import { ChoiceList } from "@/components/ui/choice-list";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { skip, useRead } from "@/lib/workspace-reads";
import { TagDot } from "./TagDot";
import { noteTagsRead, tagName } from "./note-tags";
import "./note-tags.css";

/** A note's tags, each removable where the note is being written. */
export function TagChips({
  tags,
  onRemove,
}: {
  tags: readonly string[] | undefined;
  onRemove?: (tag: string) => void;
}) {
  if (!tags?.length) return null;
  return (
    <div className="wb-tags">
      {tags.map((tag) =>
        onRemove ? (
          <RemovableTag key={tag} tag={tag} onRemove={onRemove} />
        ) : (
          <span className="wb-tag" key={tag}>
            {tag}
          </span>
        ),
      )}
    </div>
  );
}

export function RemovableTag({
  tag,
  onRemove,
}: {
  tag: string;
  onRemove: (tag: string) => void;
}) {
  return (
    <button
      type="button"
      className="wb-tag"
      aria-label={`Remove tag ${tag}`}
      onClick={() => onRemove(tag)}
    >
      {tag}
      <DesktopIcon name="X" size={12} />
    </button>
  );
}

/**
 * The tags of one or more notes. A tag on only some of them shows a dash, and
 * choosing it puts it on all.
 */
export function NoteTagPicker({
  notes,
  open,
  onOpenChange,
  onToggle,
  children,
}: {
  notes: readonly { tags?: string[] | undefined }[];
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onToggle: (tag: string, present: boolean) => void;
  /** The button the list hangs under. */
  children: ReactElement;
}) {
  const [query, setQuery] = useState("");
  const tags = useRead(noteTagsRead, open ? null : skip);
  const names = [...new Set(notes.flatMap((note) => note.tags ?? []))];
  const all = names.filter((name) =>
    notes.every((note) => note.tags?.includes(name)),
  );
  // A tag that became a group's value can still be taken off.
  const offered = (tags.value ?? []).filter(
    (tag) => !tag.grouped || names.includes(tag.name),
  );
  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        setQuery("");
        onOpenChange(next);
      }}
    >
      <PopoverTrigger asChild>{children}</PopoverTrigger>
      <PopoverContent
        variant="list"
        align="start"
        sideOffset={8}
        aria-label="Tags"
      >
        <div className="wb-tag-picker">
          <ChoiceList
            label="Tag choices"
            searchPlaceholder="Search tags…"
            query={query}
            onQueryChange={setQuery}
            groups={offered
              .filter((tag) => tag.name.includes(tagName(query)))
              .map((tag) => ({
                value: tag.name,
                label: tag.name,
                icon: <TagDot option={tag} />,
              }))}
            selected={all}
            mixed={names.filter((name) => !all.includes(name))}
            onSelect={(tag) => onToggle(tag, !all.includes(tag))}
            create={(typed) => {
              onToggle(tagName(typed), true);
              setQuery("");
            }}
            empty={(typed) => (typed ? "No matching tags" : "No tags yet")}
            {...(tags.failure && { notice: "Could not load tags" })}
          />
        </div>
      </PopoverContent>
    </Popover>
  );
}
