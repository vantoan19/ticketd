import type { RecordChange } from "./client";

type IndexedChange = { change: RecordChange; search: string | undefined };
type DocumentChange = IndexedChange & {
  change: Extract<RecordChange, { kind: "document" }>;
};

type TicketCardEntry = {
  reference: string;
  title?: string | undefined;
  status?: string | undefined;
  projectStatus?: { name: string; color: string } | undefined;
  search?: string | undefined;
  summary?: string | undefined;
};

function ticketCardsFromChanges(changes: IndexedChange[]): TicketCardEntry[] {
  const byRef = new Map<string, TicketCardEntry>();
  for (const { change, search } of changes) {
    if (change.kind !== "status" && change.kind !== "update") continue;
    if (change.gone) continue;
    const existing = byRef.get(change.reference);
    if (change.kind === "status") {
      const to = change.to_project_status?.name ?? change.to;
      const from = change.from_project_status?.name ?? change.from;
      const transition = from ? `${from} \u2192 ${to}` : to;
      byRef.set(change.reference, {
        reference: change.reference,
        title: change.title,
        status: change.to,
        projectStatus: change.to_project_status,
        summary: existing?.summary ?? transition,
        search,
      });
    } else {
      byRef.set(change.reference, {
        reference: change.reference,
        ...(existing?.title !== undefined && { title: existing.title }),
        ...(existing?.status !== undefined && { status: existing.status }),
        projectStatus: existing?.projectStatus,
        summary: change.excerpt,
      });
    }
  }
  return [...byRef.values()];
}

/** Whole sentences shown on the row before the rest folds under `N more`. */
const SHOWN = 2;

/** The result rows and inline receipts shown at the end of a Turn. */
export function receiptLayout(changes: RecordChange[], turnKey?: string) {
  const indexedChanges = changes.map((change, index) => ({
    change,
    search:
      turnKey !== undefined && (index < SHOWN || change.kind === "document")
        ? `receipt-change:${turnKey}:${index}`
        : undefined,
  }));
  const documents = indexedChanges.filter(
    (entry): entry is DocumentChange => entry.change.kind === "document",
  );
  const shown = indexedChanges
    .slice(0, SHOWN)
    .filter(({ change }) => change.kind !== "document");
  const rest = indexedChanges
    .slice(SHOWN)
    .filter(({ change }) => change.kind !== "document").length;
  const ticketCards = ticketCardsFromChanges(indexedChanges);
  const ticketRowsReplaceReceipt =
    rest === 0 &&
    shown.length > 0 &&
    shown.length === ticketCards.length &&
    shown.every(({ change }) => change.kind === "status" && !change.gone);
  return { documents, shown, rest, ticketCards, ticketRowsReplaceReceipt };
}
