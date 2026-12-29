import { g, type Infer } from "@/lib/wire-guard";
import type { Entry } from "./inboxModel";
import type { Entry as HistoryEntry } from "@/lib/api/history";

const transitionSchema = g.object({
  kind: g.literal("status"),
  from_value: g.string(),
  to_value: g.literal("In review"),
  timestamp: g.string(),
  editing_agent: g.string().nullable(),
});
const restorationSchema = g.object({
  id: g.number(),
  reference: g.string(),
  originalTimestamp: g.string(),
  originalAgent: g.string(),
  transition: transitionSchema,
});
const restorationsSchema = g.array(restorationSchema);
export type ReviewRestoration = Infer<typeof restorationSchema>;
const PREFIX = "ticketd.inbox-review-undo:";
const key = (workspaceId: string) => `${PREFIX}${workspaceId}`;

function restorationKeys(): string[] {
  return Object.keys(localStorage).filter((storageKey) =>
    storageKey.startsWith(PREFIX),
  );
}

function parseJson(raw: string | null): unknown {
  if (raw === null) return null;
  try {
    return JSON.parse(raw);
  } catch {
    return null;
  }
}

function isEmptyRestorationsJson(raw: string | null): boolean {
  const parsed = parseJson(raw);
  return Array.isArray(parsed) && parsed.length === 0;
}

function parseRestorations(raw: string | null): ReviewRestoration[] {
  const parsed = parseJson(raw);
  if (parsed === null) return [];
  const result = restorationsSchema.safeParse(parsed);
  return result.success ? result.data : [];
}

export function readReviewRestorations(
  workspaceId: string,
): ReviewRestoration[] {
  try {
    return parseRestorations(localStorage.getItem(key(workspaceId)));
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

export function hasReviewRestorations(): boolean {
  try {
    return restorationKeys().some(
      (storageKey) =>
        parseRestorations(localStorage.getItem(storageKey)).length > 0,
    );
  } catch {
    return false;
  }
}

export function pruneEmptyReviewRestorations() {
  try {
    for (const storageKey of restorationKeys()) {
      if (isEmptyRestorationsJson(localStorage.getItem(storageKey))) {
        localStorage.removeItem(storageKey);
      }
    }
  } catch {
    // Ignore storage access failures during best-effort cleanup.
  }
}
