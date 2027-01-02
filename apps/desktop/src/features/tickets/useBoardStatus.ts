import { NEEDS_INFO_STATUS_ID } from "@/lib/api/workflow-contract";
import { useEffect, useRef, useState } from "react";
import type { TicketStatus } from "@/lib/statuses";
import { client, type BrowseTicket, type Ticket } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { useTicketBoard } from "./useTicketBoard";
import { ticketStatusChoices } from "./ticket-source";
import { builtInBoardColumns, columnById } from "./board-columns";

type CountMove = ReturnType<ReturnType<typeof useTicketBoard>["beginMove"]>;

// Every `status` below is a column ID: the status's name on the built-in columns.
// `own` is the Project status to name where the columns are kinds: a menu's
// choice, or what an Undo goes back to.
type Own = BrowseTicket["project_status"];
type Attempt = { ticket: Ticket; status: string; id: string; own?: Own };
type Intent = { ticket: BrowseTicket; status: string; own?: Own };
type Review = { ticket: Ticket; status: string; own?: Own };
/** Where a card was before it moved at once, so a failure can put it back. */
export type BoardMove = { status: string; index: number; height?: number };
type Notice = { message: string; undo?: () => unknown };

/**
 * One status action shared by the card menu and pointer moves. Core owns every
 * write; the board shows the move at once (P10): the card takes its slot in
 * its new column with "Saving…" while a dashed slot holds its old place, and a
 * failure puts it back with the reason on the card. A confirmed move is said
 * in the pane's status line with Undo.
 */
export function useBoardStatus(workspace: {
  board: ReturnType<typeof useTicketBoard>;
  refresh: () => Promise<void>;
  /** Shows a Ticket in the list at once, without reporting a write. */
  patchTicket: (ticket: Ticket) => void;
  /** The write report: a status change succeeded and returned this Ticket. */
  changed: (ticket: Ticket) => Promise<void>;
}) {
  const latest = useRef(workspace);
  useEffect(() => {
    latest.current = workspace;
  });
  const busy = useRef(new Set<string>());
  const attempts = useRef(new Map<string, Attempt>());
  const intents = useRef(new Map<string, Intent>());
  const [pending, setPending] = useState<Set<string>>(new Set());
  const [moves, setMoves] = useState<ReadonlyMap<string, BoardMove>>(new Map());
  const [failures, setFailures] = useState<
    Record<string, FailureDescription | null>
  >({});
  const [notice, setNotice] = useState<{ scope: string } & Notice>({
    scope: workspace.board.key,
    message: "",
  });
  if (notice.scope !== workspace.board.key)
    setNotice({ scope: workspace.board.key, message: "" });
  const [review, setReview] = useState<Review | null>(null);
  const duplicateCountMove = useRef<CountMove | undefined>(undefined);
  const returnFocus = useRef<HTMLElement | null>(null);

  const source = () => latest.current.board.source ?? builtInBoardColumns;
  const columnOf = (ticket: BrowseTicket) => source().columnOf(ticket);
  const column = (id: string) => columnById(source(), id);

  function clearNotice() {
    setNotice({ scope: latest.current.board.key, message: "" });
  }

  function lock(reference: string, value: boolean) {
    if (value) busy.current.add(reference);
    else busy.current.delete(reference);
    setPending(new Set(busy.current));
  }
  function trackMove(reference: string, move: BoardMove | null) {
    setMoves((old) => {
      const next = new Map(old);
      if (move) next.set(reference, move);
      else next.delete(reference);
      return next;
    });
  }
  /** Shows the move at once; null when the card was not on the board. */
  function moveAtOnce(
    ticket: BrowseTicket,
    status: string,
    own?: Own,
  ): BoardMove | null {
    const height = document
      .querySelector<HTMLElement>(
        `[data-ticket-reference="${ticket.reference}"]`,
      )
      ?.getBoundingClientRect().height;
    const from = {
      ...latest.current.board.placeTicket({
        ...source().move(ticket, column(status)),
        ...(own && { project_status: own }),
        availability: null,
      }),
      ...(height && { height }),
    };
    if (from.index < 0) return null;
    trackMove(ticket.reference, from);
    return from;
  }
  /** Puts a card back where it was after a move that did not happen. */
  function putBack(ticket: BrowseTicket, from: BoardMove | null) {
    if (from && columnOf(ticket) === from.status)
      latest.current.board.placeTicket(ticket, from.index);
  }
  function restoreFocus(reference: string) {
    requestAnimationFrame(() => {
      const board = document.querySelector<HTMLElement>(
        '[aria-label="Ticket status board"]',
      );
      const trigger = board?.querySelector<HTMLElement>(
        `[aria-label="Retry status change for ${reference}"], [data-board-status-reference="${reference}"]`,
      );
      const active = document.activeElement;
      if (
        active === document.body ||
        active === returnFocus.current ||
        !active?.isConnected
      )
        (trigger ?? board)?.focus({ preventScroll: true });
    });
  }
  /**
   * Reads the Ticket anew and shows it. `written` says whether a write of this
   * Ticket succeeded: `true` is known, and `landed` says whether the read shows
   * a write that failed was committed anyway. A write that landed is reported,
   * which also reloads the list; otherwise the read is only shown, since
   * nothing was written.
   */
  async function reconcile(
    reference: string,
    written: boolean | { landed: (read: Ticket) => boolean },
    countMove?: CountMove,
  ) {
    // Successful request replays contain historical results, so only a new read is current.
    const current = await client.showTicket(reference);
    if (written === true || (written && written.landed(current))) {
      const reported = latest.current.changed(current);
      latest.current.board.confirmTicket(current, countMove);
      await reported;
    } else {
      latest.current.patchTicket(current);
      latest.current.board.confirmTicket(current);
      await latest.current.refresh();
    }
    return current;
  }
  /**
   * `previous` is the status this person moved the Ticket from and `target`
   * the one they asked for. A retried move can be a replay of an earlier write
   * while someone else has since changed the Ticket: then the saved status is
   * not this person's move, so it is explained and no Undo is offered.
   */
  async function saved(
    reference: string,
    wrote: boolean,
    previous?: string,
    target?: string,
    countMove?: CountMove,
    left?: Own,
    own?: Own,
  ) {
    const current = await reconcile(reference, wrote, countMove);
    const now = columnOf(current);
    const replaced =
      target !== undefined &&
      (now !== target ||
        (own !== undefined && current.project_status?.id !== own.id));
    const name = current.project_status?.name ?? column(now).name;
    for (;;) {
      const board = latest.current.board;
      const matches = await board.matches(current);
      if (board.key !== latest.current.board.key) continue;
      // Undo is a move back, offered unless either side needs a review.
      const undoable =
        previous !== undefined &&
        !replaced &&
        (previous !== now || left?.id !== current.project_status?.id) &&
        column(previous).kind !== "Duplicate" &&
        left?.id !== NEEDS_INFO_STATUS_ID &&
        current.status !== "Duplicate";
      setNotice({
        scope: board.key,
        message: `${
          replaced
            ? `${reference} is now ${name}. Your move to ${own?.name ?? column(target).name} was already saved`
            : `Moved ${reference} to ${name}`
        }${matches ? "" : ". It no longer matches the filters"}`,
        ...(undoable && { undo: () => choose(current, previous, left) }),
      });
      return;
    }
  }
  /** Sends one status change; true once the core has confirmed it. */
  async function submit(attempt: Attempt, from: BoardMove | null) {
    const reference = attempt.ticket.reference;
    lock(reference, true);
    setFailures((old) => ({ ...old, [reference]: null }));
    clearNotice();
    attempts.current.set(reference, attempt);
    const move = from ?? moveAtOnce(attempt.ticket, attempt.status);
    const countMove = latest.current.board.beginMove(attempt.ticket);
    try {
      const { kind } = column(attempt.status);
      // A Project's own column names its status; a kind lets the core choose.
      const named = source().defaultColumn && attempt.status !== kind;
      const to = named ? attempt.status : attempt.own?.id;
      const shown = attempt.ticket.project_status?.id;
      await client.changeTicket(
        reference,
        {
          status: kind,
          expected_status: attempt.ticket.status,
          ...(to && { project_status: to }),
          ...(shown && { expected_project_status: shown }),
        },
        attempt.id,
      );
      await saved(
        reference,
        true,
        columnOf(attempt.ticket),
        attempt.status,
        countMove,
        attempt.ticket.project_status,
        attempt.own,
      );
      attempts.current.delete(reference);
      return true;
    } catch (reason) {
      let placement =
        "Its saved status couldn't be checked. Retry to check again.";
      try {
        // The reply may have been lost after the core committed the move.
        const current = await reconcile(
          reference,
          {
            landed: (read) =>
              columnOf(read) === attempt.status &&
              (!attempt.own || read.project_status?.id === attempt.own.id),
          },
          countMove,
        );
        putBack(current, move);
        const name =
          current.project_status?.name ?? column(columnOf(current)).name;
        placement =
          columnOf(current) === columnOf(attempt.ticket)
            ? `It is still ${name}.`
            : `It is now ${name}.`;
      } catch {
        putBack(attempt.ticket, move);
      }
      const failure = describeFailure(
        reason,
        `move ${reference} to ${attempt.own?.name ?? column(attempt.status).name}`,
      );
      setFailures((old) => ({
        ...old,
        [reference]: {
          ...failure,
          sentence: `${failure.sentence} ${placement}`,
        },
      }));
      return false;
    } finally {
      countMove.finish();
      trackMove(reference, null);
      lock(reference, false);
      restoreFocus(reference);
    }
  }
  async function choose(ticket: BrowseTicket, chosen: string, own?: Own) {
    const reference = ticket.reference;
    const { columns, defaultColumn } = source();
    const has = (id: string) => columns.some((item) => item.id === id);
    // A Project's own columns are its statuses. A bare kind there is its default.
    const status =
      own && has(own.id)
        ? own.id
        : own || !defaultColumn || has(chosen)
          ? chosen
          : ticket.status === chosen
            ? columnOf(ticket)
            : defaultColumn(chosen as TicketStatus);
    /** Already set means the same status, not only the same column. */
    const already = (read: BrowseTicket) =>
      columnOf(read) === status && (!own || read.project_status?.id === own.id);
    if (
      busy.current.has(reference) ||
      review?.ticket.reference === reference ||
      status === NEEDS_INFO_STATUS_ID ||
      own?.id === NEEDS_INFO_STATUS_ID ||
      already(ticket)
    )
      return;
    intents.current.set(reference, { ticket, status, own });
    const previous = attempts.current.get(reference);
    if (
      previous?.status === status &&
      previous.own?.id === own?.id &&
      columnOf(previous.ticket) === columnOf(ticket)
    ) {
      await submit(previous, null);
      return;
    }
    attempts.current.delete(reference);
    returnFocus.current = document.querySelector<HTMLElement>(
      `button[data-board-status-reference="${reference}"]`,
    );
    lock(reference, true);
    clearNotice();
    setFailures((old) => ({ ...old, [reference]: null }));
    // A move that needs a review (to or from Duplicate) waits for it.
    const { kind } = column(status);
    const reviewed =
      kind === "Duplicate" ||
      (ticket.status === "Duplicate" && Boolean(ticket.duplicate_of));
    let from = reviewed ? null : moveAtOnce(ticket, status, own);
    try {
      // Authority may have changed since the card was read. The write also validates atomically.
      const current = await client.showTicket(reference);
      latest.current.patchTicket(current);
      if (already(current)) {
        await saved(reference, false);
        from = null;
        return;
      }
      if (current.trashed || !ticketStatusChoices(current).includes(kind)) {
        putBack(current, from);
        from = null;
        await latest.current.refresh();
        throw new Error(
          "This status is no longer available. Review the current status choices",
        );
      }
      if (
        kind === "Duplicate" ||
        (current.status === "Duplicate" && current.duplicate_of)
      ) {
        putBack(current, from);
        from = null;
        setReview({ ticket: current, status, own });
        return;
      }
      lock(reference, false);
      const move = from;
      from = null;
      await submit(
        { ticket: current, status, id: crypto.randomUUID(), own },
        move,
      );
    } catch (reason) {
      putBack(ticket, from);
      setFailures((old) => ({
        ...old,
        [reference]: describeFailure(
          reason,
          `change the status of ${reference}`,
        ),
      }));
    } finally {
      trackMove(reference, null);
      lock(reference, false);
      restoreFocus(reference);
    }
  }
  return {
    choose,
    pending,
    moves,
    failures,
    notice: notice.scope === workspace.board.key ? notice.message : "",
    noticeUndo: notice.scope === workspace.board.key ? notice.undo : undefined,
    dismissNotice: clearNotice,
    review,
    returnFocus,
    cancelReview() {
      const reference = review?.ticket.reference;
      setReview(null);
      if (reference) restoreFocus(reference);
    },
    confirmLeave(status: string) {
      if (!review) return;
      const { ticket, own } = review;
      setReview(null);
      void submit({ ticket, status, id: crypto.randomUUID(), own }, null);
    },
    beginDuplicate() {
      const move = review
        ? latest.current.board.beginMove(review.ticket)
        : undefined;
      duplicateCountMove.current = move;
      return () => {
        move?.finish();
        if (duplicateCountMove.current === move)
          duplicateCountMove.current = undefined;
      };
    },
    completeDuplicate: () =>
      review
        ? saved(
            review.ticket.reference,
            true,
            undefined,
            undefined,
            duplicateCountMove.current,
          )
        : Promise.resolve(),
    reconcileDuplicate: async () => {
      if (review)
        await reconcile(
          review.ticket.reference,
          {
            landed: (read) => columnOf(read) === review.status,
          },
          duplicateCountMove.current,
        );
    },
    retry(reference: string) {
      if (busy.current.has(reference)) return;
      const attempt = attempts.current.get(reference);
      const intent = intents.current.get(reference);
      if (attempt) void submit(attempt, null);
      else if (intent) void choose(intent.ticket, intent.status, intent.own);
    },
    /** Hides a card's failure once read (its × or a later success). */
    dismissFailure(reference: string) {
      setFailures((old) => ({ ...old, [reference]: null }));
    },
  };
}
