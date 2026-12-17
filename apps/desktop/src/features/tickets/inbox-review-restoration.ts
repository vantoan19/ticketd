import { z } from "zod";
import type { Entry } from "./inboxModel";
import type { Entry as HistoryEntry } from "@/lib/api/history";

const transitionSchema = z.object({
  kind: z.literal("status"),
  from_value: z.string(),
  to_value: z.literal("In review"),
  timestamp: z.string(),
  editing_agent: z.string().nullable(),
});
const restorationSchema = z.object({
  id: z.number(),
  reference: z.string(),
  originalTimestamp: z.string(),
  originalAgent: z.string(),
  transition: transitionSchema,
});
const restorationsSchema = z.array(restorationSchema);
export type ReviewRestoration = z.infer<typeof restorationSchema>;
const PREFIX = "ticketd.inbox-review-undo:";
const key = (workspaceId: string) => `${PREFIX}${workspaceId}`;

function parseRestorations(raw: string | null): {
  entries: ReviewRestoration[];
  emptyArray: boolean;
} {
  if (raw === null) return { entries: [], emptyArray: false };
  try {
    const parsed: unknown = JSON.parse(raw);
    if (Array.isArray(parsed) && parsed.length === 0) {
      return { entries: [], emptyArray: true };
    }
    const result = restorationsSchema.safeParse(parsed);
    return {
      entries: result.success ? result.data : [],
      emptyArray: false,
    };
  } catch {
    return { entries: [], emptyArray: false };
  }
}

export function readReviewRestorations(
  workspaceId: string,
): ReviewRestoration[] {
  try {
    const storageKey = key(workspaceId);
    const { entries, emptyArray } = parseRestorations(
      localStorage.getItem(storageKey),
    );
    if (emptyArray) localStorage.removeItem(storageKey);
    return entries;
  } catch {
    return [];
  }
}

export function writeReviewRestorations(
  workspaceId: string,
  entries: ReviewRestoration[],
) {
  if (entries.length === 0) {
    localStorage.removeItem(key(workspaceId));
    return;
  }
  localStorage.setItem(key(workspaceId), JSON.stringify(entries));
}

export function restorationFor(
  entry: Entry,
  transition: HistoryEntry,
): ReviewRestoration {
  return restorationSchema.parse({
    id: entry.id,
    reference: entry.reference,
    originalTimestamp: entry.timestamp,
    originalAgent: entry.editing_agent,
    transition,
  });
}

export function hasReviewRestorations() {
  try {
    const keys = Object.keys(localStorage).filter((storageKey) =>
      storageKey.startsWith(PREFIX),
    );
    let found = false;
    for (const storageKey of keys) {
      const { entries, emptyArray } = parseRestorations(
        localStorage.getItem(storageKey),
      );
      if (emptyArray) {
        localStorage.removeItem(storageKey);
      } else if (entries.length > 0) {
        found = true;
      }
    }
    return found;
  } catch {
    return false;
  }
}
