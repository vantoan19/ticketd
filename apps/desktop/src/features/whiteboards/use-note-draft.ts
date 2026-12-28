import { useRef, useState } from "react";
import { z } from "zod";
import { useDraftRecovery } from "@/lib/draft-recovery-context";

const schema = z.object({
  text: z.string(),
  picture: z.object({ uri: z.string(), name: z.string() }).nullable(),
  tags: z.array(z.string()).default([]),
});
export type NoteDraft = z.infer<typeof schema>;

const EMPTY: NoteDraft = { text: "", picture: null, tags: [] };

export const draftBody = ({ text, picture }: NoteDraft) =>
  [
    picture && `![${picture.name.replace(/[[\]]/g, "")}](${picture.uri})`,
    text.trim(),
  ]
    .filter(Boolean)
    .join("\n\n");

/**
 * What is being written for a board, kept until it is added, pictures included
 * (ADR 0009). Each board keeps its own; Scratchpad's sheet and field share one.
 */
export function useNoteDraft(boardId: string) {
  const recovery = useDraftRecovery();
  const owner = `note:${boardId}`;
  // Drafts of the boards this window has written on: newer than what is stored.
  const [drafts, setDrafts] = useState(() => new Map<string, NoteDraft>());
  // The picture arrives after a while: it must join the text typed meanwhile.
  const latest = useRef(drafts);
  const of = (map: Map<string, NoteDraft>) =>
    map.get(owner) ?? recovery.read(owner, schema) ?? EMPTY;
  const draft = of(drafts);
  const change = (patch: Partial<NoteDraft>) => {
    const next = { ...of(latest.current), ...patch };
    latest.current = new Map(latest.current).set(owner, next);
    setDrafts(latest.current);
    const blank = !next.text && !next.picture && !next.tags.length;
    void recovery
      .put(
        owner,
        blank ? null : next,
        blank || !next.picture ? [] : [draftBody(next)],
      )
      // The provider reports a failed write and keeps the text here.
      .catch(() => {});
  };
  return {
    draft,
    change,
    /** The draft as of now, for work that finishes later. */
    current: () => of(latest.current),
    empty: !draft.text.trim() && !draft.picture,
  };
}
