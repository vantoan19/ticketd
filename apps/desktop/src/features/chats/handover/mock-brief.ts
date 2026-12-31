import { ChatError } from "@/features/chats/client";
import {
  type BriefEdit,
  type HandoverBrief,
  handoverBriefSchema,
} from "@/features/chats/handover/brief";

type Section = HandoverBrief["sections"][number];

// Invented, like everything in the mock.
const EXCERPTS: Section[] = ["request", "answer"].map((kind, at) => ({
  id: `message:mock-${at}`,
  kind: kind as Section["kind"],
  title: kind === "request" ? "Your request" : "The answer",
  body:
    kind === "request"
      ? "Make the sync retry safe."
      : "The retry now waits for the first write to settle.",
  original: null,
  author: kind === "request" ? null : "The last Agent",
  at: "2027-01-01T09:00:00Z",
  source: { message: `mock-${at}` },
  caution: false,
  attachments: [],
  changed: false,
  version: "1",
}));

/** Briefs of pending handoffs, held as core holds the edits of each. */
export function mockHandoverBriefs() {
  const edits = new Map<
    string,
    Map<string, { text?: string; removed?: boolean; version: number }>
  >();
  let version = 1;
  const read = (handoverId: string) => {
    const saved = edits.get(handoverId);
    const sections: Section[] = [];
    const leftOut: HandoverBrief["left_out"] = [];
    for (const excerpt of EXCERPTS) {
      const edit = saved?.get(excerpt.id);
      const section = {
        ...excerpt,
        body: edit?.text ?? excerpt.body,
        original: edit?.text === undefined ? null : excerpt.body,
        version: String(edit?.version ?? 1),
      };
      if (edit?.removed) leftOut.push({ section, why: "removed" });
      else sections.push(section);
    }
    const used = sections.reduce(
      (sum, section) => sum + section.body.length,
      0,
    );
    return handoverBriefSchema.parse({
      handover_id: handoverId,
      sections,
      left_out: leftOut,
      more_left_out: false,
      room: { limit: 8000, used, over: Math.max(0, used - 8000) },
      version: sections.map((s) => `${s.id}:${s.version}`).join(),
    });
  };
  return {
    read,
    edit(handoverId: string, changes: readonly BriefEdit[]) {
      const saved = new Map(edits.get(handoverId));
      for (const change of changes) {
        if (!EXCERPTS.some((excerpt) => excerpt.id === change.id))
          throw new ChatError(
            "failed",
            "that excerpt is no longer part of the handoff",
          );
        version += 1;
        const last = saved.get(change.id);
        if (change.action === "undo") saved.delete(change.id);
        else if (change.action === "text")
          saved.set(change.id, { ...last, text: change.text, version });
        else
          saved.set(change.id, {
            ...last,
            removed: change.action === "remove",
            version,
          });
      }
      edits.set(handoverId, saved);
      return read(handoverId);
    },
  };
}
