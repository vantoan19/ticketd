import { isConvertedTicketTag } from "@/lib/api/ticket-tag-groups";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import {
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type {
  TicketTagColor,
  TicketTagIcon,
} from "@/lib/api/ticket-tag-groups";
import {
  client,
  type BrowseTicket,
  type Project,
  type Ticket,
} from "@/lib/api/client";
import { inboxClient } from "@/lib/api/inbox";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  outcomeDecisions,
  type DuplicateDecision,
  type StepDecision,
  type SubmitDuplicateOutcome,
} from "@/lib/api/outcome-decisions";
import { NEEDS_INFO_STATUS_ID, type Way } from "@/lib/api/workflow-contract";
import { workflowDecision } from "@/features/tickets/ticket-outcomes";
import { failureText } from "@/lib/api/describe-failure";
import { planAssignmentChoices } from "@/features/plans/plan-assignment";
import {
  archivedProjectHint,
  archivedProjectMatch,
  projectAssignmentChoices,
} from "@/features/projects/project-assignment";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  externalSource,
  ticketStatusOptions,
  ticketStatusChoices,
} from "@/features/tickets/ticket-source";
import { useWorkspaceStatusColumns } from "@/features/tickets/workspace-statuses";
import {
  namedStatus,
  type BoardColumnSpec,
} from "@/features/tickets/board-columns";
import { statusWord } from "@/lib/statuses";
import { reminderPresets } from "@/features/tickets/reminder-presets";
import { TicketMoveContext } from "@/features/workflow/ticket-move-controller";
import { ticketTypeUndo } from "@/features/tickets/ticket-type-undo";
import type { TicketCommandScope } from "@/lib/ticket-command-actions";
import {
  ordinaryTagChoice,
  ticketTagChoices,
  useTicketTagVocabulary,
  type TicketTagChoice,
} from "@/features/tickets/ticket-tag-choices";

type Option = {
  value: string;
  label: string;
  selected?: boolean;
  group?: string;
  groupId?: string;
  change?: TicketTagChoice;
  color?: TicketTagColor | undefined;
  /** A status choice: what it writes, and the icon's kind. */
  status?: BoardColumnSpec;
  artwork?: TicketTagIcon | null;
  way?: Way;
  meta?: string;
  disabled?: boolean;
  reason?: string;
};
export function useTicketCommands({
  reference,
  initialTicket,
  open,
  scope,
  query,
  projects,
  plans,
  keepTagPickerOpen = false,
  close,
  refresh,
}: {
  initialTicket: BrowseTicket | null;
  reference: string | null;
  open: boolean;
  scope: TicketCommandScope | null;
  query: string;
  projects: Project[];
  plans: { id: string; name: string; archived: boolean }[];
  keepTagPickerOpen?: boolean;
  close: () => void;
  /** The write report, with the Ticket the write returned. */
  refresh: (returned?: Ticket) => Promise<void>;
}) {
  const move = useContext(TicketMoveContext);
  const workspaceStatuses = useWorkspaceStatusColumns();
  const [target, setTarget] = useState<Ticket | null>(null);
  const [tags, setTags] = useState<string[]>([]);
  const tagRead = useTicketTagVocabulary(open && scope === "Tags");
  const [due, setDue] = useState<string | null>(null);
  const [reminderLoaded, setReminderLoaded] = useState<string | null>(null);
  const [reminderReads, setReminderReads] = useState(0);
  const reminderAttempt = useRef<{
    key: string;
    requestId: string;
    dueAt: string | null;
    previousDue: string | null;
  } | null>(null);
  const [error, setError] = useState("");
  const [retry, setRetry] = useState<(() => void) | null>(null);
  const opening = useMemo(
    () => ({ open, reference, scope }),
    [open, reference, scope],
  );
  const currentOpening = useRef<typeof opening | null>(null);
  useLayoutEffect(() => {
    currentOpening.current = opening;
    return () => {
      currentOpening.current = null;
    };
  }, [opening]);
  const [pendingOpening, setPendingOpening] = useState<typeof opening | null>(
    null,
  );
  const pending = pendingOpening === opening;
  const [duplicate, setDuplicate] = useState(false);
  const [duplicateOutcome, setDuplicateOutcome] = useState<StepDecision | null>(
    null,
  );
  const outcomeAttempt = useRef<{ key: string; requestId: string } | null>(
    null,
  );
  const [leaving, setLeaving] = useState<string | null>(null);
  const blocked =
    editingBlockedReason(useWorkspaceState()) !== null ||
    !!target?.trashed ||
    (scope === "Tags" && tagRead.vocabulary?.read_only === true);
  const line = useStatusLine();
  useEffect(() => {
    if (!open || !reference) return;
    let active = true;
    void client
      .showTicket(reference)
      .then((value) => {
        if (active) {
          setTarget(value);
          setError("");
        }
      })
      .catch((reason: unknown) => {
        if (active) {
          const message = failureText(reason, "load ticket actions");
          setError(message);
          line.show({ message, tone: "error" });
        }
      });
    return () => {
      active = false;
    };
  }, [open, reference, line]);
  useEffect(() => {
    if (!open || scope !== "Tags") return;
    let active = true;
    void client
      .searchTags(query)
      .then((value) => {
        if (active) setTags(value);
      })
      .catch((reason: unknown) => {
        if (active) {
          const message = failureText(reason, "load tag suggestions");
          setError(message);
          line.show({ message, tone: "error" });
        }
      });
    return () => {
      active = false;
    };
  }, [open, scope, query, line]);
  useEffect(() => {
    if (!open || !reference || scope !== "Reminder") return;
    let active = true;
    void inboxClient
      .reminder(reference)
      .then((value) => {
        if (active) {
          setDue(value);
          setReminderLoaded(reference);
          setRetry(null);
          setError("");
        }
      })
      .catch((reason: unknown) => {
        if (active) {
          const message = failureText(reason, "load reminder");
          setError(message);
          setRetry(() => () => setReminderReads((value) => value + 1));
          line.show({ message, tone: "error" });
        }
      });
    return () => {
      active = false;
    };
  }, [open, reference, scope, line, reminderReads]);
  // The Ticket a flow that outlives the palette (the duplicate review) was
  // started on. The palette's own copy goes with it, and the list may not
  // hold the Ticket, so the flow keeps the one it began with.
  const [flowTicket, setFlowTicket] = useState<BrowseTicket | null>(null);
  const flowing = duplicate || leaving !== null;
  const ticket =
    (flowing ? flowTicket : null) ??
    (initialTicket && "body" in initialTicket ? initialTicket : null) ??
    (target?.reference === reference ? target : null) ??
    initialTicket;
  const workflows = useWorkflowSetup(
    open && scope === "Status" && !!ticket?.place,
  ).value?.workflows;
  const presets = reminderPresets(new Date());
  let options: Option[] = [];
  if (ticket) {
    if (scope === "Status") {
      const place = ticket.place;
      const ways = place?.visit
        ? (place.ways ?? []).filter(({ to }) =>
            ticketStatusChoices(ticket).includes(to.kind),
          )
        : [];
      const next = ways.map((way) => ({
        value: `outcome:${way.outcome}`,
        label: way.name,
        group: "Next",
        groupId: "outcomes",
        meta: way.instead
          ? `${way.to.name} instead · saved step removed`
          : way.to.name,
        status: way.to,
        way,
      }));
      const ordinary = ticketStatusOptions(
        ticket,
        projects,
        workspaceStatuses,
        workflows,
      )
        .filter(
          ({ id }) => id !== NEEDS_INFO_STATUS_ID || place?.step.id === id,
        )
        .map((status) => {
          const selected =
            (ticket.project_status?.id ?? ticket.status) === status.id;
          const restricted =
            place?.step.only_outcomes ||
            place?.step.id === NEEDS_INFO_STATUS_ID;
          const disabled =
            !selected &&
            !!restricted &&
            status.kind !== "Canceled" &&
            status.kind !== "Duplicate" &&
            !ways.some(({ to }) => to.id === status.id);
          // As the Board's card menu: its source does not take this status.
          const owner =
            !selected &&
            status.kind !== ticket.status &&
            !ticketStatusChoices(ticket).includes(status.kind)
              ? externalSource(ticket)
              : null;
          return {
            value: status.id,
            label:
              status.id === "Duplicate"
                ? ticket.status === "Duplicate"
                  ? "Change canonical ticket…"
                  : "Mark as duplicate…"
                : status.name,
            selected,
            color: status.color,
            status,
            ...(next.length && {
              group: "Other statuses",
              groupId: "statuses",
            }),
            ...(owner && {
              disabled: true,
              reason: `Status choices follow ${owner.provider_name}.`,
            }),
            ...(disabled && {
              disabled,
              reason:
                place?.step.id === NEEDS_INFO_STATUS_ID
                  ? "Answer to return to the workflow."
                  : `Choose one of the outcomes for ${place?.step.name}.`,
            }),
          };
        });
      options = [...next, ...ordinary];
    }
    if (scope === "Project")
      options = [
        ...projectAssignmentChoices(projects, ticket.project_id).map(
          (option) => ({
            ...option,
            selected: option.value === ticket.project_id,
          }),
        ),
        {
          value: "",
          label: "No project",
          selected: ticket.project_id === null,
        },
      ];
    if (scope === "Plan")
      options = planAssignmentChoices(plans, ticket.plan_id);
    if (scope === "Tags" && tagRead.vocabulary)
      options = ticketTagChoices(ticket.tags, tags, tagRead.vocabulary, true);
    if (scope === "Reminder")
      options = [
        ...presets.map((p) => ({ value: p.key, label: p.label })),
        { value: "custom", label: "Custom…" },
        ...(due ? [{ value: "dismiss", label: "Dismiss reminder" }] : []),
      ];
  }
  options = options.filter((option) =>
    option.label.toLowerCase().includes(query.trim().toLowerCase()),
  );
  if (
    ticket &&
    scope === "Tags" &&
    tagRead.vocabulary &&
    query.trim() &&
    !isConvertedTicketTag(tagRead.vocabulary, query) &&
    !options.some(
      (option) => option.label.toLowerCase() === query.trim().toLowerCase(),
    )
  )
    options.push(
      ordinaryTagChoice(query.trim().toLowerCase(), ticket.tags, true),
    );
  if (scope === "Project" && query.trim()) {
    const needle = query.trim().toLowerCase();
    options = options.filter((option) =>
      option.label.toLowerCase().includes(needle),
    );
  }
  const archivedMatch =
    scope === "Project" && options.length === 0
      ? archivedProjectMatch(projects, query)
      : undefined;
  async function apply(
    value: string,
    confirmed = false,
    customAt?: string,
    read?: Ticket,
  ) {
    // The copy shown may be older than the Workspace; `read` is one just made.
    const subject = read ?? ticket;
    if (
      !subject ||
      currentOpening.current !== opening ||
      blocked ||
      pending ||
      !scope ||
      (scope === "Reminder" && reminderLoaded !== subject.reference)
    )
      return;
    if (
      (scope === "Status" &&
        (subject.project_status?.id ?? subject.status) === value &&
        (value !== "Duplicate" || externalSource(subject))) ||
      (scope === "Project" && value === (subject.project_id ?? ""))
    ) {
      // Only a read made now says it is already set (the ADR's check before a
      // write); a copy from before a change elsewhere would close without writing.
      if (!read) {
        setPendingOpening(opening);
        let current: Ticket;
        try {
          current = await client.showTicket(subject.reference);
        } catch (reason) {
          if (currentOpening.current !== opening) return;
          const message = failureText(
            reason,
            `check the ${scope.toLowerCase()}`,
          );
          setError(message);
          line.show({ message, tone: "error" });
          return;
        } finally {
          setPendingOpening((pending) =>
            pending === opening ? null : pending,
          );
        }
        return apply(value, confirmed, customAt, current);
      }
      close();
      return;
    }

    const option = options.find((entry) => entry.value === value);
    if (option?.disabled) return;
    const way = scope === "Status" ? option?.way : undefined;
    const outcome = way && workflowDecision(subject, way);
    if (way && outcome) {
      if (way.to.kind === "Duplicate") {
        setFlowTicket(subject);
        setDuplicateOutcome(outcome);
        close();
        setDuplicate(true);
      } else {
        const key = JSON.stringify([subject.reference, outcome]);
        if (outcomeAttempt.current?.key !== key)
          outcomeAttempt.current = { key, requestId: crypto.randomUUID() };
        const requestId = outcomeAttempt.current.requestId;
        setPendingOpening(opening);
        try {
          const result = await decideOutcome(
            subject.reference,
            outcome,
            requestId,
          );
          outcomeAttempt.current = null;
          if (currentOpening.current === opening) close();
          await refresh(result);
        } catch (reason) {
          const failure = toFailure(reason);
          const message = failureText(failure, `choose ${way.name}`);
          if (
            failure.code === "conflict" ||
            failure.code === "review_changed"
          ) {
            outcomeAttempt.current = null;
            if (currentOpening.current === opening) close();
            await refresh();
          } else if (currentOpening.current === opening) {
            setError(message);
            setRetry(() => () => void apply(value));
          }
          line.show({ message, tone: "error" });
        } finally {
          setPendingOpening((current) =>
            current === opening ? null : current,
          );
        }
      }
      return;
    }
    if (scope === "Status" && value === "Duplicate") {
      setDuplicateOutcome(null);
      setFlowTicket(subject);
      close();
      setDuplicate(true);
      return;
    }
    if (
      scope === "Status" &&
      subject.status === "Duplicate" &&
      subject.duplicate_of &&
      !confirmed
    ) {
      setFlowTicket(subject);
      close();
      setLeaving(value);
      return;
    }
    const reference = subject.reference;
    if (scope === "Project" && move) {
      const destination =
        projects.find((project) => project.id === value)?.name ?? "No project";
      const requestId = crypto.randomUUID();
      const previousStatus = statusWord(subject);
      close();
      async function moveTicket() {
        try {
          const result = await move?.({
            requestId,
            tickets: [reference],
            to: { kind: "project", id: value || null },
            title: `Move ${reference} to ${destination}?`,
            label: "Move ticket",
          });
          if (!result) return;
          const written = result.tickets.find(
            (item) => item.reference === reference,
          );
          const message =
            written && statusWord(written) !== previousStatus
              ? `Moved to ${destination}. ${previousStatus} is now ${statusWord(written)}.`
              : `Moved ${reference} to ${destination}`;
          line.show({
            message,
            undo: ticketTypeUndo(
              result.change,
              (tickets) => refresh(tickets?.[0]),
              line,
            ),
          });
          await refresh(written);
        } catch (reason) {
          line.show({
            message: failureText(reason, `move ${reference} to ${destination}`),
            tone: "error",
            action: { label: "Retry", run: moveTicket },
          });
        }
      }
      await moveTicket();
      return;
    }
    let forward: () => Promise<Ticket | void>;
    let undo: (() => Promise<Ticket | void>) | undefined;
    let message: string | undefined;
    let failureAction = `change ${scope.toLowerCase()}`;
    switch (scope) {
      case "Status": {
        const chosen = ticketStatusOptions(
          subject,
          projects,
          workspaceStatuses,
          workflows,
        ).find((status) => status.id === value);
        const own = chosen && namedStatus(chosen);
        let saved: Ticket | undefined;
        const guard = (from: BrowseTicket | undefined) =>
          from?.project_status && {
            expected_project_status: from.project_status.id,
          };
        forward = async () =>
          (saved = await client.changeTicket(reference, {
            status: chosen?.kind ?? value,
            ...(own && { project_status: own.id }),
            ...guard(subject),
          }));
        undo = () =>
          client.changeTicket(reference, {
            status: subject.status,
            ...(subject.project_status && {
              project_status: subject.project_status.id,
            }),
            ...guard(saved),
          });
        message = `Moved ${reference} to ${chosen?.name ?? value}`;
        break;
      }
      case "Project": {
        const destination =
          projects.find((project) => project.id === value)?.name ??
          "No project";
        failureAction = `move ${reference} to ${destination}`;
        let moved: Ticket | undefined;
        forward = async () =>
          (moved = await client.changeTicket(reference, {
            project_id: value || null,
          }));
        // Moving back alone would give the kind's default, so name the status.
        undo = () =>
          client.changeTicket(reference, {
            project_id: subject.project_id,
            ...(moved &&
              (subject.project_status || moved.project_status) && {
                status: subject.status,
                expected_status: moved.status,
                ...(subject.project_status && {
                  project_status: subject.project_status.id,
                }),
                ...(moved.project_status && {
                  expected_project_status: moved.project_status.id,
                }),
              }),
          });
        message = `Moved ${reference} to ${destination}`;
        break;
      }
      case "Plan":
        forward = () => client.setPlan(reference, value || null);
        undo = () => client.setPlan(reference, subject.plan_id);
        message = value
          ? `Added ${reference} to ${plans.find((p) => p.id === value)?.name ?? value}`
          : `Removed ${reference} from its Plan`;
        break;
      case "Tags": {
        const choice = options.find((option) => option.value === value)?.change;
        if (!choice) return;
        if (choice.kind === "group") {
          const { group, previous, next } = choice;
          const from = previous?.id ?? null;
          const to = next?.id ?? null;
          forward = () =>
            client.setTicketTagGroupValue(reference, group.id, from, to);
          // Reaffirming a value also settles assignments waiting on sync.
          if (from === to) break;
          undo = () =>
            client.setTicketTagGroupValue(reference, group.id, to, from);
          if (next) {
            message = previous
              ? `Changed ${reference} from ${previous.name} to ${next.name}`
              : `Added ${next.name} to ${reference}`;
          } else if (previous) {
            message = `Removed ${previous.name} from ${reference}`;
          }
          break;
        }
        const { name } = choice;
        const removing = subject.tags.includes(name);
        forward = () =>
          client.changeTag(
            removing ? "remove_tag" : "add_tag",
            reference,
            name,
          );
        undo = () =>
          client.changeTag(
            removing ? "add_tag" : "remove_tag",
            reference,
            name,
          );
        message = `${removing ? "Removed" : "Added"} ${name} ${removing ? "from" : "to"} ${reference}`;
        break;
      }
      case "Reminder": {
        const dueAt =
          customAt ??
          presets.find((p) => p.key === value)?.at.toISOString() ??
          null;
        const key = JSON.stringify([reference, value, customAt ?? null]);
        if (reminderAttempt.current?.key !== key)
          reminderAttempt.current = {
            key,
            requestId: crypto.randomUUID(),
            dueAt,
            previousDue: due,
          };
        const attempt = reminderAttempt.current;
        const undoRequestId = crypto.randomUUID();
        forward = async () => {
          await inboxClient.snooze(reference, attempt.dueAt, attempt.requestId);
          if (reminderAttempt.current === attempt)
            reminderAttempt.current = null;
        };
        undo = () =>
          inboxClient.snooze(reference, attempt.previousDue, undoRequestId);
        message = dueAt
          ? `Set a reminder for ${reference}`
          : `Dismissed reminder for ${reference}`;
        break;
      }
    }
    setPendingOpening(opening);
    try {
      const written = await forward();
      // A status belongs to one Project, so a move can change the ticket's.
      if (
        scope === "Project" &&
        written &&
        statusWord(written) !== statusWord(subject)
      )
        message = `Moved to ${projects.find((project) => project.id === value)?.name ?? "No project"}. ${statusWord(subject)} is now ${statusWord(written)}.`;
      if (currentOpening.current === opening) {
        setRetry(null);
        setError("");
        if (keepTagPickerOpen && scope === "Tags" && written)
          setTarget(written);
        else close();
      }
      const reverse = undo;
      if (message)
        line.show({
          message,
          ...(reverse &&
          (scope !== "Status" || subject.status !== "Duplicate") &&
          (scope !== "Project" ||
            !projects.some(
              (project) =>
                project.id === subject.project_id && project.archived,
            ))
            ? {
                undo: async () => {
                  const restored = (await reverse()) ?? undefined;
                  if (
                    scope === "Tags" &&
                    restored &&
                    currentOpening.current === opening
                  )
                    setTarget(restored);
                  await refresh(restored);
                },
              }
            : {}),
        });
      await refresh(written ?? undefined).catch((reason: unknown) =>
        line.show({
          message: `Saved, not refreshed. ${failureText(reason, "refresh the ticket")}`,
          tone: "error",
          action: { label: "Retry", run: () => refresh(written ?? undefined) },
        }),
      );
    } catch (reason) {
      const message = failureText(reason, failureAction);
      if (currentOpening.current === opening) {
        setError(message);
        if (scope === "Reminder")
          setRetry(() => () => {
            void apply(value, confirmed, customAt);
          });
      }
      line.show({ message, tone: "error" });
    } finally {
      setPendingOpening((pending) => (pending === opening ? null : pending));
    }
  }
  async function decideOutcome(
    reference: string,
    action: StepDecision,
    requestId: string,
    duplicate?: DuplicateDecision,
  ) {
    const result = await outcomeDecisions.decide(
      reference,
      action,
      requestId,
      undefined,
      duplicate,
    );
    const undo = crypto.randomUUID();
    line.show({
      message: `Moved ${reference} to ${statusWord(result.ticket)}`,
      undo: async () =>
        refresh(
          await outcomeDecisions.undo(reference, result.decision_id, undo),
        ),
    });
    return result.ticket;
  }

  function submitDuplicate(
    reference: string,
    action: StepDecision,
  ): SubmitDuplicateOutcome {
    return (review, requestId) =>
      decideOutcome(reference, action, requestId, review);
  }

  function prepareDuplicateOutcome(
    value: string,
  ): SubmitDuplicateOutcome | undefined {
    const way = options.find((option) => option.value === value)?.way;
    if (!ticket || way?.to.kind !== "Duplicate" || blocked) return undefined;
    const action = workflowDecision(ticket, way);
    return action && submitDuplicate(ticket.reference, action);
  }

  return {
    ticket,
    options,
    optionGroups:
      scope === "Tags" || scope === "Status" ? groupOptions(options) : [],
    projectHint: archivedMatch ? archivedProjectHint(archivedMatch) : undefined,
    apply,
    blocked,
    pending: pending || (scope === "Reminder" && reminderLoaded !== reference),
    due,
    error: error || (scope === "Tags" ? tagRead.error : ""),
    retry: retry ?? (scope === "Tags" && tagRead.error ? tagRead.retry : null),
    duplicate,
    setDuplicate,
    prepareDuplicateOutcome,
    applyDuplicateOutcome:
      duplicateOutcome && flowTicket
        ? submitDuplicate(flowTicket.reference, duplicateOutcome)
        : undefined,
    leaving,
    // `leaving` is what a choice saves; the question says its name.
    leavingName:
      flowTicket &&
      ticketStatusOptions(
        flowTicket,
        projects,
        workspaceStatuses,
        workflows,
      ).find(({ id }) => id === leaving)?.name,
    setLeaving,
  };
}

function groupOptions(options: Option[]) {
  const groups = new Map<
    string,
    { heading: string | undefined; options: Option[] }
  >();
  for (const option of options) {
    const key = option.groupId ?? "ordinary-tags";
    const group = groups.get(key);
    if (group) group.options.push(option);
    else groups.set(key, { heading: option.group, options: [option] });
  }
  return [...groups.values()];
}
