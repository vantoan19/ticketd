import { useCallback, useContext, useEffect, useRef, useState } from "react";
import {
  client,
  type BulkChange,
  type Ticket,
  type TicketMetadata,
} from "@/lib/api/client";
import { TicketMoveContext } from "@/features/workflow/ticket-move-controller";
import { ticketTypesClient } from "@/lib/api/ticket-types";
import type { StatusLine } from "@/components/ui/use-status-line";
import { ticketTypeUndo } from "./ticket-type-undo";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { read, skip, useRead } from "@/lib/workspace-reads";

const NOTICE_MS = 4000;
// How many tickets one metadata read names: the core's page limit.
const PER_READ = 100;

type SelectedTicket = Pick<
  TicketMetadata,
  "reference" | "status" | "plan_id" | "project_id" | "project_status"
>;

/**
 * The Status and Plan of each selected ticket by reference, whether it is listed
 * or not and wherever the filters put it now. Like every read it is read again
 * after each change and own write, so the bulk menus count the whole selection
 * (list B-04). A ticket gone to the Trash is left out.
 */
const selectionRead = read({
  key: "bulk-selection",
  call: async (references: string[]) => {
    const found: Record<string, SelectedTicket> = {};
    for (let start = 0; start < references.length; start += PER_READ) {
      const page = await client.findTicketMetadataByReference(
        references.slice(start, start + PER_READ),
      );
      for (const item of page) found[item.reference] = item;
    }
    return found;
  },
  failure: "count the selected tickets",
});

/** The selected tickets as last read, by reference; undefined until read. */
export function useSelectedTickets(selection: string[]) {
  return useRead(selectionRead, selection.length > 0 ? selection : skip).value;
}

type Change =
  | {
      kind: "status";
      status: string;
      /** The shared Project's status, and what each ticket showed. */
      own?: { projectStatus?: string; expected?: Record<string, string> };
      summary: string;
    }
  | { kind: "organization"; change: BulkChange; summary: string }
  | { kind: "type"; ticketType: string | null; summary: string };

export type BulkFailure = {
  /** The ticket that prevented the batch, when the core named one. */
  reference: string | null;
  /** False when the core rejected the batch itself; sending it again fails the same way. */
  retryable: boolean;
  /** Public copy and diagnostic Details, with certainty only for rejected batches. */
  description: FailureDescription;
};

/** What the review of a bulk move asks, and its button. */
function moveWords(change: Change, count: number) {
  if (change.kind !== "type")
    return { title: "Move the selected tickets?", label: "Move tickets" };
  return change.ticketType
    ? { title: `${change.summary}?`, label: "Set type" }
    : { title: `Clear the type on ${count} tickets?`, label: "Clear type" };
}

/**
 * Bulk edit state for the ticket list: the selection, the last failure or
 * confirmation, and request submission. A retry of the same selection and
 * change reuses its request ID so the core can deduplicate it. A batch applies
 * to every selected ticket or to none. A successful batch is reported once with
 * every returned ticket. A retry that reused its request ID may be a replay of
 * the first outcome (ADR 0002), older than a later edit, so it is reported
 * without rows and the refresh supplies current data.
 */
export function useBulkEdit(
  report: (returned?: readonly Ticket[]) => Promise<void>,
) {
  const move = useContext(TicketMoveContext);
  const [selection, setSelection] = useState<string[]>([]);
  const [ownerView, setOwnerView] = useState<string | null>(null);
  const [failure, setFailure] = useState<BulkFailure | null>(null);
  const [notice, setNotice] = useState<{
    message: string;
    undo?: (line: StatusLine) => () => Promise<void>;
  } | null>(null);
  const [pending, setPending] = useState(false);
  const request = useRef<{ key: string; id: string } | null>(null);
  const lastChange = useRef<Change | null>(null);
  const viewKeyRef = useRef<string | null>(null);
  const ownerViewRef = useRef<string | null>(null);
  const generationRef = useRef(0);

  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => setNotice(null), NOTICE_MS);
    return () => clearTimeout(timer);
  }, [notice]);

  function select(next: string[]) {
    generationRef.current += 1;
    const nextOwner = next.length > 0 ? viewKeyRef.current : null;
    ownerViewRef.current = nextOwner;
    setOwnerView(nextOwner);
    setSelection(next);
    setFailure(null);
    lastChange.current = null;
  }

  const clearSelection = useCallback(() => {
    generationRef.current += 1;
    ownerViewRef.current = null;
    setOwnerView(null);
    setSelection([]);
    setPending(false);
    setFailure(null);
    setNotice(null);
    request.current = null;
    lastChange.current = null;
  }, []);

  /**
   * Binds the list's current view key to this selection. Clears the selection
   * whenever a list mounts or updates into a different view than the one that
   * owns the active selection (including across Inbox detours).
   */
  const bindView = useCallback(
    (viewKey: string) => {
      viewKeyRef.current = viewKey;
      if (ownerViewRef.current !== null && ownerViewRef.current !== viewKey) {
        clearSelection();
      }
    },
    [clearSelection],
  );

  async function submit(change: Change) {
    const startedGen = ++generationRef.current;
    const startedView = viewKeyRef.current;
    const submittedSelection = selection;
    const payload =
      change.kind === "status"
        ? [change.status, change.own]
        : change.kind === "type"
          ? change.ticketType
          : change.change;
    const key = JSON.stringify([submittedSelection, change.kind, payload]);
    const retried = request.current?.key === key;
    const current =
      retried && request.current
        ? request.current
        : { key, id: crypto.randomUUID() };
    request.current = current;
    const requestId = current.id;
    lastChange.current = change;
    setPending(true);
    setFailure(null);
    setNotice(null);
    const stillActive = () =>
      viewKeyRef.current === startedView &&
      generationRef.current === startedGen;
    let settledGen = startedGen;
    try {
      const to =
        change.kind === "type"
          ? { kind: "type" as const, id: change.ticketType }
          : change.kind === "organization" &&
              change.change.project_id !== undefined
            ? { kind: "project" as const, id: change.change.project_id }
            : null;
      const applyMove = to && move;
      const moved =
        to && applyMove
          ? await applyMove({
              requestId,
              tickets: submittedSelection,
              to,
              ...moveWords(change, submittedSelection.length),
            })
          : change.kind === "type"
            ? await ticketTypesClient.changeTickets(requestId, {
                tickets: submittedSelection,
                ticket_type: change.ticketType,
              })
            : null;
      if (applyMove && !moved) {
        if (stillActive()) {
          request.current = null;
          lastChange.current = null;
        }
        return;
      }
      const returned =
        change.kind === "status"
          ? await client.bulkStatus(
              submittedSelection,
              change.status,
              requestId,
              change.own,
            )
          : change.kind === "organization" && !moved
            ? await client.bulkChange(
                submittedSelection,
                change.change,
                requestId,
              )
            : moved?.tickets;
      if (stillActive()) {
        settledGen = ++generationRef.current;
        request.current = null;
        lastChange.current = null;
        setSelection([]);
        setNotice({
          message: change.summary,
          ...(moved && {
            undo: (line) => ticketTypeUndo(moved.change, report, line),
          }),
        });
      }
      await report(retried ? undefined : returned);
    } catch (reason) {
      if (stillActive()) {
        settledGen = ++generationRef.current;
        setFailure(bulkFailure(reason, submittedSelection));
      }
    } finally {
      if (generationRef.current === settledGen) setPending(false);
    }
  }

  const captureSelectionGuard = useCallback(() => {
    const startView = viewKeyRef.current;
    const startGeneration = generationRef.current;
    return () =>
      viewKeyRef.current === startView &&
      generationRef.current === startGeneration;
  }, []);

  return {
    selection,
    failure,
    notice: notice?.message ?? "",
    noticeUndo: notice?.undo,
    pending,
    bindView,
    /**
     * Captures the active view and selection generation before an async read
     * such as "Select all matching". Returns whether the selection still
     * belongs to that exact view and has not been modified since capture.
     */
    captureSelectionGuard,
    isCurrentView(viewKey: string) {
      return ownerView === null || ownerView === viewKey;
    },
    toggle(reference: string) {
      select(
        selection.includes(reference)
          ? selection.filter((item) => item !== reference)
          : [...selection, reference],
      );
    },
    selectAll(references: string[]) {
      select([...new Set([...selection, ...references])]);
    },
    // Stable, so effects that clear the selection do not rerun on every render.
    clearSelection,
    /** Drops the selection and any pending retry, e.g. after a restore. */
    reset: clearSelection,
    applyStatus: (
      status: string,
      summary: string,
      own?: { projectStatus?: string; expected?: Record<string, string> },
    ) => submit({ kind: "status", status, summary, ...(own && { own }) }),
    applyOrganization: (change: BulkChange, summary: string) =>
      submit({ kind: "organization", change, summary }),
    applyType: (ticketType: string | null, summary: string) =>
      submit({ kind: "type", ticketType, summary }),
    /** Resends the failed change; the same selection reuses its request ID. */
    retry: () => (lastChange.current ? submit(lastChange.current) : undefined),
  };
}

export type BulkEdit = ReturnType<typeof useBulkEdit>;

/** Names the ticket the core rejected, when it said which operation failed. */
function bulkFailure(reason: unknown, selection: string[]): BulkFailure {
  const failure = toFailure(reason);
  const reference =
    failure.code === "batch_operation" && failure.index !== null
      ? (selection[failure.index] ?? null)
      : null;
  const described = describeFailure(
    failure,
    reference
      ? `change ${reference}`
      : `change ${selection.length} ${selection.length === 1 ? "ticket" : "tickets"}`,
  );
  const retryable =
    failure.code !== "batch_operation" && described.action === "retry";
  return {
    retryable,
    reference,
    description: {
      ...described,
      // Only a structured batch rejection confirms that no operation ran.
      // Transport failures can lose the reply after commit; the same ID is safe to retry.
      sentence:
        failure.code === "batch_operation"
          ? "The batch was rejected. Nothing changed. Open Details to review the reason."
          : `${described.sentence} The selection is kept.`,
      action: retryable ? "retry" : null,
    },
  };
}
