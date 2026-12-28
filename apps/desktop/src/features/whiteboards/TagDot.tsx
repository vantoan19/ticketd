import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import type { HashOption } from "./note-tags";
import "./note-tags.css";

/** A tag's mark: its artwork, or a dot in its color; a ring for a new one. */
export function TagDot({ option }: { option: HashOption }) {
  if (option.icon)
    return (
      <TagChoiceIcon color={option.color} icon={option.icon} size="picker" />
    );
  return (
    <i
      aria-hidden
      className="wb-dot"
      data-tag-color={option.create ? undefined : option.color}
      data-new={option.create || undefined}
    />
  );
}
