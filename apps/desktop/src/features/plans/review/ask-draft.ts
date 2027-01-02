import { useContext, useState } from "react";
import { z } from "zod";
import type { PlanChangeTarget } from "@/lib/api/plan-reviews";
import {
  DraftRecoveryReadyContext,
  useDraftRecovery,
} from "@/lib/draft-recovery-context";

const draftSchema = z.object({
  words: z.string(),
  target: z
    .discriminatedUnion("kind", [
      z.object({ kind: z.literal("new"), ticket_type: z.string().nullable() }),
      z.object({ kind: z.literal("reopen"), reference: z.string() }),
    ])
    .nullable(),
});
export type AskDraft = { words: string; target: PlanChangeTarget | null };

/** What you have written for a Plan's change and not sent yet. */
export function useAskDraft(planId: string) {
  const recovery = useDraftRecovery();
  const ready = useContext(DraftRecoveryReadyContext);
  const owner = `plan-ask:${planId}`;
  const [local, setLocal] = useState<AskDraft | null>();
  function stored(): AskDraft | null {
    if (recovery.active) return recovery.read(owner, draftSchema);
    try {
      const raw = localStorage.getItem(`ticketd:${owner}`);
      return raw === null ? null : draftSchema.parse(JSON.parse(raw));
    } catch {
      return null;
    }
  }
  const draft = local !== undefined ? local : ready ? stored() : null;
  function keep(next: AskDraft | null) {
    const kept = next && (next.words || next.target) ? next : null;
    setLocal(kept);
    if (recovery.active)
      void recovery.put(owner, kept, kept ? [kept.words] : []).catch(() => {});
    else if (kept)
      localStorage.setItem(`ticketd:${owner}`, JSON.stringify(kept));
    else localStorage.removeItem(`ticketd:${owner}`);
  }
  return [draft, keep] as const;
}
