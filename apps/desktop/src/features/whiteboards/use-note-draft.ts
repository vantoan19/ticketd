import { useRef, useState } from "react";
import { z } from "zod";
import { useDraftRecovery } from "@/lib/draft-recovery-context";
import { SCRATCHPAD_BOARD_ID } from "./api";

const schema = z.object({
  text: z.string(),
  picture: z.object({ uri: z.string(), name: z.string() }).nullable(),
});
export type NoteDraft = z.infer<typeof schema>;

const EMPTY: NoteDraft = { text: "", picture: null };
/** The sheet and the field on the open Scratchpad are one draft. */
const OWNER = `note:${SCRATCHPAD_BOARD_ID}`;

export const draftBody = ({ text, picture }: NoteDraft) =>
  [
    picture && `![${picture.name.replace(/[[\]]/g, "")}](${picture.uri})`,
    text.trim(),
  ]
    .filter(Boolean)
    .join("\n\n");

/** What is being written, kept until it is added, pictures included (ADR 0009). */
export function useNoteDraft() {
  const recovery = useDraftRecovery();
  const [draft, setDraft] = useState(
    () => recovery.read(OWNER, schema) ?? EMPTY,
  );
  // The picture arrives after a while: it must join the text typed meanwhile.
  const latest = useRef(draft);
  const change = (patch: Partial<NoteDraft>) => {
    const next = { ...latest.current, ...patch };
    latest.current = next;
    setDraft(next);
    const blank = !next.text && !next.picture;
    void recovery
      .put(
        OWNER,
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
    current: () => latest.current,
    empty: !draft.text.trim() && !draft.picture,
  };
}
