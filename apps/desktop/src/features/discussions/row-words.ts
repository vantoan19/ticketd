/** What a discussion's row is called where only its passage or first words name it. */
import type { Discussion } from "@/lib/api/discussions";

export type RowWords = (item: Discussion) => string;

export const quotedWords: RowWords = (item) =>
  item.anchor
    ? item.anchor_state.state === "ambiguous" ||
      item.anchor_state.state === "missing"
      ? `Original passage · ${item.anchor.original_quote}`
      : item.anchor.original_quote
    : (item.first_entry?.body ?? "Discussion");
