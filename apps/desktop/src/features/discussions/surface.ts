/** Where the texts a record's discussions are attached to are on screen. */
import type { DiscussionSource, NewSelection } from "@/lib/api/discussions";

/** What the next comment is on. */
export type Target = {
  source: DiscussionSource;
  selection: NewSelection | null;
};

export type Surface = {
  /** The source whose text holds `node`, and that text's element. */
  sourceAt: (
    node: Node,
  ) => { source: DiscussionSource; element: HTMLElement } | null;
  elementOf: (source: DiscussionSource) => HTMLElement | null;
  /** A passage's count follows its words, instead of standing beside the text. */
  inlineCounts?: boolean;
};

export const sameSource = (a: DiscussionSource, b: DiscussionSource) =>
  a.kind === b.kind && a.id === b.id;

/** The Document or Ticket a source belongs to. */
export const recordOf = ({ kind, id }: DiscussionSource) =>
  kind === "ticket_update" ? id.slice(0, id.indexOf("/")) : id;

/** How a question about `source` is addressed. */
export const askOn = (source: DiscussionSource) =>
  source.kind === "document"
    ? { documentId: source.id }
    : { documentId: null, source };

/** A Ticket's description and its updates, as rendered inside `column`. */
export function ticketSurface(
  ticketId: string,
  column: HTMLElement | null,
): Surface {
  const description = () =>
    column?.querySelector<HTMLElement>(".description-document") ?? null;
  return {
    inlineCounts: true,
    sourceAt: (node) => {
      const from = node instanceof Element ? node : node.parentElement;
      if (!from || !column?.contains(from)) return null;
      const note = from.closest<HTMLElement>(".activity-note");
      const update =
        note?.closest<HTMLElement>("[data-update-id]")?.dataset.updateId;
      if (note && update)
        return {
          source: { kind: "ticket_update", id: `${ticketId}/${update}` },
          element: note,
        };
      const element = description();
      return element?.contains(from)
        ? { source: { kind: "ticket", id: ticketId }, element }
        : null;
    },
    elementOf: (source) => {
      if (source.kind === "ticket") return description();
      const update = source.id.slice(ticketId.length + 1);
      const rows = column?.querySelectorAll<HTMLElement>("[data-update-id]");
      const row = Array.from(rows ?? []).find(
        (candidate) => candidate.dataset.updateId === update,
      );
      return row?.querySelector<HTMLElement>(".activity-note") ?? null;
    },
  };
}
