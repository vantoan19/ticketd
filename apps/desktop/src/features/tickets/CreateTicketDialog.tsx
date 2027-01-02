import { setNoteLink } from "@/features/whiteboards/note-links";
import type { NewTicketSeed } from "./new-ticket-request";
import { useContext, useEffect, useRef, useState, type RefObject } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { Field, FieldLabel, FieldTitle } from "@/components/ui/field";
import { LazyMarkdownEditor } from "@/features/markdown/LazyMarkdownEditor";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Textarea } from "@/components/ui/textarea";
import { TITLE_MAX_LENGTH } from "@/lib/limits";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { DraftPropertyPicker, DraftBlockerPicker } from "./DraftPropertyPicker";
import { TagChoiceIcon } from "./TagChoiceIcon";
import { ticketTagChoices, useTicketTagVocabulary } from "./ticket-tag-choices";
import { IconButton } from "@/components/ui/icon-button";
import { matchesShortcut } from "@/lib/shortcuts";
import { Switch } from "@/components/ui/switch";
import { client, type FieldInput, type Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import { namedStatus, statusChoices, statusColumnsFor } from "./board-columns";
import { WorkspaceStatusColumns } from "./workspace-statuses";
import { loadPreferences } from "@/lib/preferences";
import { z } from "zod";
import {
  DraftRecoveryGate,
  useDraftRecovery,
} from "@/lib/draft-recovery-context";
import { agentsRead } from "@/features/agents/reads-boot";
import { useStepAutomations } from "@/features/workflow/step-starts";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import { skip, useRead } from "@/lib/workspace-reads";
import type { TicketType } from "@/lib/api/ticket-types";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { DraftFieldControl } from "./DraftFieldControl";
import { fieldInputsForSubmit } from "./fields-editor";
import { fieldOffered, withWorkspaceFields } from "./fields";
import { useWorkspaceFieldColumns } from "./workspace-fields";
import { ticketTypeChoices } from "./ticket-type-choices";
import "./create-ticket.css";
import { EVERYDAY_WORKFLOW_ID } from "@/lib/api/workflow-contract";

type Draft = {
  title: string;
  body: string;
  ticketType?: string | undefined;
  /** Present only while the starting description has not been edited. */
  bodyFromType?: string | undefined;
  status: string;
  /** A status available to `project`, by ID, of the kind in `status`. */
  projectStatus?: string | undefined;
  statusSpecified?: boolean | undefined;
  project: string;
  plan: string;
  tags: string[];
  blockers?: string[] | undefined;
  fields?: Record<string, FieldInput> | undefined;
  submittedFields?: Record<string, FieldInput> | undefined;
  restored: boolean;
  requestId?: string | undefined;
  followCreated?: boolean | undefined;
  createMore?: boolean | undefined;
  notes?: string[] | undefined;
  filled?: string | undefined;
};
const draftFieldSchema = z.record(
  z.string(),
  z.union([z.string(), z.number(), z.boolean(), z.array(z.string()), z.null()]),
);
const draftSchema = z.object({
  title: z.string(),
  body: z.string(),
  ticketType: z.string().optional(),
  bodyFromType: z.string().optional(),
  status: z.string(),
  projectStatus: z.string().optional(),
  statusSpecified: z.boolean().optional(),
  project: z.string(),
  plan: z.string(),
  tags: z.array(z.string()),
  blockers: z.array(z.string()).optional(),
  fields: draftFieldSchema.optional(),
  submittedFields: draftFieldSchema.optional(),
  restored: z.boolean(),
  requestId: z.string().uuid().optional(),
  followCreated: z.boolean().optional(),
  createMore: z.boolean().optional(),
  /** The notes whose words it holds: the ticket links to each. */
  notes: z.array(z.string()).optional(),
  /** The draft as a note filled it in; the same still means untouched. */
  filled: z.string().optional(),
});

const print = (draft: Draft) =>
  JSON.stringify([
    draft.title,
    draft.body,
    draft.tags,
    draft.status,
    draft.projectStatus,
    draft.project,
    draft.plan,
    draft.blockers ?? [],
    draft.ticketType,
    ...(draft.fields ? [draft.fields] : []),
  ]);
function draftOfType(draft: Draft, type: TicketType | undefined): Draft {
  const fill = !draft.body.trim() || draft.bodyFromType !== undefined;
  return {
    ...draft,
    ticketType: type?.id,
    ...(fill && {
      body: type?.description ?? "",
      bodyFromType: type?.description ? type.id : undefined,
    }),
  };
}

/** What a new ticket may also be given, beside its title and where it goes. */
export type NewTicketProperties = {
  blockers?: string[] | undefined;
  projectStatus?: string | undefined;
  ticketType?: string | undefined;
  fields?: Record<string, FieldInput> | undefined;
};

type CreateTicketDialogProps = {
  open: boolean;
  /** The status a status group's Add action starts the ticket with. */
  initialStatus?: string;
  initialType?: string | null | undefined;
  /**
   * A passage to start the description with (Create ticket from selection).
   * The title stays empty and nothing saves until Create; a new `key` seeds
   * again, and an unsent draft keeps what it has and gains the passage below.
   */
  seed?: NewTicketSeed & { key: number; project: string | null };
  onOpenChange: (open: boolean) => void;
  triggerRef: RefObject<HTMLElement | null>;
  navigation: { project: string; plan: string };
  projects: Project[];
  plans: Plan[];
  create: (
    title: string,
    body: string,
    status: string,
    project: string | null,
    plan: string | null,
    tags: string[],
    keepOpen: boolean,
    requestId?: string,
    followCreated?: boolean,
    properties?: NewTicketProperties,
  ) => Promise<string>;
};

/** Opens once stored recovery has loaded, so an unsent ticket comes back with it. */
export function CreateTicketDialog(props: CreateTicketDialogProps) {
  return (
    <DraftRecoveryGate>
      <RecoveredCreateTicketDialog {...props} />
    </DraftRecoveryGate>
  );
}

function RecoveredCreateTicketDialog({
  open,
  onOpenChange,
  triggerRef,
  navigation,
  initialStatus,
  initialType,
  seed,
  projects,
  plans,
  create,
}: CreateTicketDialogProps) {
  const recovery = useDraftRecovery();
  const workspaceStatuses = useContext(WorkspaceStatusColumns);
  const workspaceFields = useWorkspaceFieldColumns();
  const tagRead = useTicketTagVocabulary(open);
  const workflowRead = useWorkflowSetup(open);
  const [expanded, setExpanded] = useState(false);
  const [savedDraft, setDraft] = useState<Draft | null>(() => {
    const saved = recovery.read("new-ticket", draftSchema);
    return saved ? { ...saved, restored: true } : null;
  });
  const [closingDraft, setClosingDraft] = useState<Draft | null>(null);
  const types = workflowRead.value?.ticket_types ?? [];
  const chosenTypeId = (savedDraft ?? closingDraft)?.ticketType;
  const chosenType = types.find((type) => type.id === chosenTypeId);
  const starts = useStepAutomations(open).value;
  const agents = useRead(
    agentsRead,
    open && (chosenType?.agent_id || starts?.some(({ on }) => on))
      ? null
      : skip,
  ).value;
  const defaultAgent = agents?.find(
    (agent) => agent.id === chosenType?.agent_id,
  );
  const [editorGeneration, setEditorGeneration] = useState(0);
  useEffect(() => {
    const payload =
      savedDraft &&
      (savedDraft.requestId ||
        savedDraft.title ||
        savedDraft.body ||
        savedDraft.ticketType ||
        Object.keys(savedDraft.fields ?? {}).length)
        ? savedDraft
        : null;
    void recovery
      .put("new-ticket", payload, savedDraft?.body ? [savedDraft.body] : [])
      .catch(() => {});
  }, [savedDraft, recovery]);
  // One failure for the whole dialog, above the footer. A workspace-level
  // cause is also in the band, so this says only what it means for this ticket.
  const [error, setError] = useState<FailureDescription | null>(null);
  const workspaceBlocked = editingBlockedReason(useWorkspaceState());
  const [confirmNewTicket, setConfirmNewTicket] = useState(false);
  const [pendingAction, setPendingAction] = useState<string | null>(null);
  const pending = pendingAction !== null;
  const [completedCreation, setCompletedCreation] = useState<{
    reference: string;
    createMore: boolean;
  } | null>(null);
  const lock = useRef(false);
  // Title is disabled while creating, and a disabled field cannot take focus,
  // so Create more asks for focus once the field is enabled again.
  const refocusTitle = useRef(false);
  useEffect(() => {
    if (!pending && refocusTitle.current) {
      refocusTitle.current = false;
      titleRef.current?.focus();
    }
  }, [pending]);
  const [vocabulary, setVocabulary] = useState<string[]>([]);
  const [createMore, setCreateMore] = useState(savedDraft?.createMore ?? false);
  const [announcement, setAnnouncement] = useState("");
  // "Created T-FV16." stays readable in the footer for a while (list C-06).
  useEffect(() => {
    if (!announcement) return;
    const timer = window.setTimeout(() => setAnnouncement(""), 6000);
    return () => window.clearTimeout(timer);
  }, [announcement]);
  const titleRef = useRef<HTMLTextAreaElement>(null);
  // The body scrolls inside a viewport-bound dialog, so a failure below the
  // fold would leave "Retry safely" unexplained: bring the notice into view.
  const errorRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (error) errorRef.current?.scrollIntoView?.({ block: "nearest" });
  }, [error]);
  // A named Board column starts the ticket in that status.
  const startingIn = (value: string, statusSpecified: boolean) => {
    const own = statusColumnsFor(
      navigation.project === "unlinked" || navigation.project === "all"
        ? null
        : navigation.project,
      projects,
      workspaceStatuses ?? [],
    )?.find((status) => status.id === value);
    const step =
      own ??
      workflowRead.value?.workflows
        .flatMap(({ steps }) => steps)
        .find(({ id }) => id === value && !id.startsWith("builtin-"));
    return step
      ? { status: step.kind, projectStatus: step.id, statusSpecified }
      : { status: value, projectStatus: undefined, statusSpecified };
  };
  const startingType = types.find((type) => type.id === initialType);
  // Opening from a group's Add action sets its property on an editable draft.
  const [wasOpen, setWasOpen] = useState(false);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) {
      setClosingDraft(null);
      if (
        savedDraft &&
        !savedDraft.requestId &&
        (initialStatus || initialType === null || startingType)
      ) {
        const placed = initialStatus
          ? { ...savedDraft, ...startingIn(initialStatus, true) }
          : savedDraft;
        setDraft(
          initialType === null || startingType
            ? draftOfType(placed, startingType)
            : placed,
        );
      }
    }
  }
  const blankDraft = (): Draft => ({
    title: "",
    body: startingType?.description ?? "",
    ticketType: startingType?.id,
    bodyFromType: startingType?.description ? startingType.id : undefined,
    ...startingIn(initialStatus ?? "Todo", initialStatus !== undefined),
    project:
      projects.find(
        (project) => project.id === navigation.project && !project.archived,
      )?.id ?? "",
    plan: navigation.plan,
    tags: [],
    restored: false,
  });
  if (open && !savedDraft) setDraft(blankDraft());
  const [seeded, setSeeded] = useState(0);
  if (open && seed && seed.key !== seeded) {
    setSeeded(seed.key);
    const base = savedDraft ?? blankDraft();
    // A ticket already being submitted is not edited under its retry, and a
    // draft holding this note comes back as it was left.
    if (!base.requestId && !(seed.note && base.notes?.includes(seed.note))) {
      // What another note filled in, and nobody touched, gives way.
      const used =
        (base.title.trim() || base.body.trim()) &&
        !(seed.note && base.filled === print(base));
      const project = projects.find(
        (candidate) => candidate.id === seed.project && !candidate.archived,
      );
      setEditorGeneration((value) => value + 1);
      if (used)
        setDraft({
          ...base,
          body: [base.body.trimEnd(), seed.title, seed.body]
            .filter(Boolean)
            .join("\n\n"),
          bodyFromType: undefined,
          tags: [...new Set([...base.tags, ...(seed.tags ?? [])])],
          ...(seed.note && { notes: [...(base.notes ?? []), seed.note] }),
        });
      else {
        const into = project?.id ?? (seed.note ? "" : base.project);
        const next: Draft = {
          ...base,
          title: seed.title ?? base.title,
          body: seed.body,
          bodyFromType: undefined,
          tags: seed.tags ?? base.tags,
          // A note fills in the whole ticket: no Project or Plan of its own.
          project: into,
          ...(into !== base.project && { projectStatus: undefined }),
          plan: seed.note ? "" : base.plan,
          restored: false,
          notes: seed.note ? [seed.note] : [],
        };
        setDraft({ ...next, filled: seed.note ? print(next) : undefined });
      }
    }
  }
  // Each note's own way to show the link, for a draft that holds several.
  const onLinked = useRef(new Map<string, (reference: string) => void>());
  useEffect(() => {
    if (seed?.note && seed.onLinked)
      onLinked.current.set(seed.note, seed.onLinked);
  }, [seed]);
  // The page under it can tell: a board hides the bar over its selected note.
  useEffect(() => {
    if (!open) return;
    document.body.dataset.createTicket = "";
    return () => void delete document.body.dataset.createTicket;
  }, [open]);
  useEffect(() => {
    if (!open) return;
    let active = true;
    const timer = window.setTimeout(() => {
      void client
        .searchTags("")
        .then((tags) => {
          if (active) setVocabulary(tags);
        })
        .catch(() => {
          if (active) setVocabulary([]);
        });
    }, 150);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [open]);
  // Recovery owns savedDraft; this snapshot only keeps the exiting UI alive.
  const draft = savedDraft ?? (open ? null : closingDraft);
  if (!draft) return null;
  const tagChoices = tagRead.vocabulary
    ? ticketTagChoices(draft.tags, vocabulary, tagRead.vocabulary, true)
    : [];
  const update = (patch: Partial<Draft>) =>
    setDraft((old) => old && { ...old, ...patch });
  const fieldValues = draft.fields ?? {};
  const project = projects.find(({ id }) => id === draft.project);
  const effectiveFields = withWorkspaceFields(
    workspaceFields,
    project?.fields,
    project?.name,
    project?.field_overrides,
  );
  const allFields = new Map(
    [
      ...workspaceFields,
      ...projects.flatMap(({ fields }) => fields ?? []),
      ...effectiveFields,
    ].map((field) => [field.id, field]),
  );
  const kept = Object.keys(fieldValues).flatMap((id) => {
    if (effectiveFields.some((field) => field.id === id)) return [];
    const field = allFields.get(id);
    return field ? [field] : [];
  });
  const placedFields = [...effectiveFields, ...kept].filter(
    (field) =>
      field.type !== "agent" &&
      fieldOffered(
        field,
        { tags: draft.tags, ticket_type: chosenType },
        Object.hasOwn(fieldValues, field.id),
      ),
  );
  // Which Workflow a ticket of the chosen type follows in a Project is core's
  // answer: a Project's own copy or choice wins over the type's Workflow.
  function followedBy(
    projectId: string,
    typeId: string | null = chosenType?.id ?? null,
  ) {
    return workflowRead.value?.follows?.find(
      (follow) =>
        follow.project_id === (projectId || null) &&
        follow.ticket_type_id === typeId,
    )?.workflow_id;
  }
  function workflowFor(projectId: string) {
    const followed = followedBy(projectId);
    // Everyday is the Workspace's statuses. Statuses a Project keeps are no
    // named Workflow, so neither is looked up.
    return followed === EVERYDAY_WORKFLOW_ID
      ? undefined
      : workflowRead.value?.workflows.find(({ id }) => id === followed);
  }
  function statusesFor(projectId: string) {
    return (
      workflowFor(projectId)?.steps ??
      statusColumnsFor(
        followedBy(projectId) === EVERYDAY_WORKFLOW_ID
          ? null
          : projectId || null,
        projects,
        workspaceStatuses ?? [],
      )
    );
  }
  const workflow = workflowFor(draft.project);
  const statuses = statusesFor(draft.project);
  const configuredStart =
    workflow && !draft.statusSpecified && !draft.requestId
      ? workflow.steps.find(({ start }) => start)
      : undefined;
  const chosenId = statuses?.some(({ id }) => id === draft.projectStatus)
    ? draft.projectStatus
    : (configuredStart?.id ??
      statuses?.find(
        ({ kind, default: preferred }) => preferred && kind === draft.status,
      )?.id ??
      draft.status);
  // One Agent is named: the one that looks at the new ticket first.
  const starter = starts?.find((step) => step.on && step.step_id === chosenId);
  const starterName = agents?.find(({ id }) => id === starter?.agent)?.name;
  const choices = statusChoices(statuses, draft.status).filter(
    ({ id }) => id !== "Duplicate",
  );
  const chosen = choices.find(({ id }) => id === chosenId);
  const ownStatus =
    chosen && !chosen.id.startsWith("builtin-")
      ? namedStatus(chosen)
      : undefined;
  function close() {
    if (completedCreation) return;
    const dirty = !!(
      draft!.requestId ||
      draft!.title.trim() ||
      draft!.body.trim() ||
      draft!.ticketType ||
      Object.keys(fieldValues).length
    );
    if (dirty) update({ restored: true });
    else {
      setClosingDraft(draft);
      setDraft(null);
    }
    setConfirmNewTicket(false);
    setAnnouncement("");
    onOpenChange(false);
  }
  async function submit() {
    const currentDraft = draft!;
    if (workspaceBlocked && !currentDraft.requestId && !completedCreation)
      return;
    if (
      lock.current ||
      (!completedCreation &&
        !currentDraft.requestId &&
        !currentDraft.title.trim())
    )
      return;
    setError(null);
    lock.current = true;
    setPendingAction(primaryLabel);
    let submittedCreation = completedCreation;
    let submission = currentDraft;
    let creationAttempted = false;
    try {
      if (!submittedCreation) {
        const waitingForStatuses =
          !workflow &&
          !workspaceStatuses &&
          (!currentDraft.project ||
            followedBy(currentDraft.project) === EVERYDAY_WORKFLOW_ID ||
            projects.some(
              (project) =>
                project.id === currentDraft.project &&
                project.status_source === "workspace",
            ));
        submission = {
          ...currentDraft,
          requestId: currentDraft.requestId ?? crypto.randomUUID(),
          followCreated:
            currentDraft.followCreated ?? loadPreferences().followCreated,
          createMore,
          submittedFields:
            currentDraft.submittedFields ??
            (currentDraft.fields
              ? fieldInputsForSubmit(currentDraft.fields, allFields)
              : undefined),
          // A kept draft may name a status its Project never had or lost. Decided with
          // the request ID, so a retry sends exactly what the first try sent.
          status: currentDraft.requestId
            ? currentDraft.status
            : (chosen?.kind ?? currentDraft.status),
          projectStatus:
            currentDraft.requestId || waitingForStatuses
              ? currentDraft.projectStatus
              : ownStatus?.id,
        };
        setDraft(submission);
        recovery.retry();
        await recovery.put(
          "new-ticket",
          submission,
          submission.body ? [submission.body] : [],
        );
        await recovery.flush();
        creationAttempted = true;
        const reference = await create(
          submission.title,
          submission.body,
          submission.status,
          submission.project || null,
          submission.plan || null,
          submission.tags,
          createMore,
          submission.requestId,
          submission.followCreated,
          {
            blockers: submission.blockers?.length
              ? submission.blockers
              : undefined,
            projectStatus: submission.projectStatus,
            ticketType: submission.ticketType,
            fields: submission.submittedFields,
          },
        );
        // Before the draft goes: a retry creates nothing new and links again.
        for (const note of submission.notes ?? []) {
          await setNoteLink(note, reference, true);
          onLinked.current.get(note)?.(reference);
        }
        submittedCreation = { reference, createMore };
        setCompletedCreation(submittedCreation);
      }
      // A failed release is cached by the recovery store. Finish cleanup must
      // clear and retry that failure itself before deciding the draft is gone.
      recovery.retry();
      await recovery.flush();
      await recovery.put("new-ticket", null, []);
      setCompletedCreation(null);
      if (submittedCreation.createMore) {
        setEditorGeneration((value) => value + 1);
        setDraft({
          title: "",
          body: chosenType?.description ?? "",
          ticketType: submission.ticketType,
          bodyFromType: chosenType?.description
            ? submission.ticketType
            : undefined,
          status: submission.status,
          projectStatus: submission.projectStatus,
          project: submission.project,
          plan: submission.plan,
          tags: submission.tags,
          blockers: submission.blockers ?? [],
          restored: false,
        });
        setAnnouncement(`Created ${submittedCreation.reference}`);
        refocusTitle.current = true;
      } else {
        setClosingDraft(draft);
        setDraft(null);
      }
    } catch (reason) {
      if (submittedCreation) {
        const failure = describeFailure(reason, "clear the draft");
        setError({
          ...failure,
          sentence: `${submittedCreation.reference} was created. ${failure.sentence}`,
        });
      } else if (creationAttempted) {
        const failure = describeFailure(reason, "confirm the new ticket");
        if (
          failure.code === "project_archived" ||
          failure.code === "ticket_type" ||
          failure.code === "invalid_ticket_field"
        ) {
          setDraft({
            ...submission,
            requestId: undefined,
            followCreated: undefined,
            createMore: undefined,
            submittedFields: undefined,
          });
          if (failure.code === "ticket_type") void workflowRead.retry();
          setError({ ...failure, title: "Couldn't create the ticket" });
        } else {
          setError({
            ...failure,
            sentence: `${failure.sentence} Retry safely: it never creates a second ticket.`,
          });
        }
      } else {
        const failure = describeFailure(reason, "create the ticket");
        setError({
          ...failure,
          sentence: `${failure.sentence} Your draft is kept on this device.`,
        });
      }
    } finally {
      lock.current = false;
      setPendingAction(null);
    }
  }
  async function editAsNewTicket() {
    if (lock.current || completedCreation) return;
    const next = { ...draft!, restored: true };
    delete next.requestId;
    delete next.followCreated;
    delete next.createMore;
    delete next.submittedFields;
    lock.current = true;
    setPendingAction(primaryLabel);
    setError(null);
    try {
      recovery.retry();
      await recovery.put("new-ticket", next, next.body ? [next.body] : []);
      await recovery.flush();
      setDraft(next);
      setConfirmNewTicket(false);
      refocusTitle.current = true;
    } catch (reason) {
      const failure = describeFailure(reason, "save the edited draft");
      setError({
        ...failure,
        sentence: `${failure.sentence} The original submission can still be retried.`,
      });
    } finally {
      lock.current = false;
      setPendingAction(null);
    }
  }
  const hasSubmission = !!draft.requestId;
  const fieldsLocked = pending || hasSubmission || !!completedCreation;
  const primaryLabel =
    pendingAction ??
    (completedCreation
      ? "Finish cleanup"
      : hasSubmission
        ? "Retry safely"
        : "Create ticket");
  const blockedReason =
    !hasSubmission && !draft.title.trim()
      ? // Right after Create more, the result keeps the slot (list C-06).
        announcement
        ? `${announcement}.`
        : ""
      : pending
        ? "Creating…"
        : workspaceBlocked && !error
          ? workspaceBlocked
          : null;
  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => (next ? onOpenChange(true) : close())}
      onExitComplete={() => setClosingDraft(null)}
      title="New ticket"
      variant="create"
      expanded={expanded}
      headerActions={
        <IconButton
          type="button"
          label={expanded ? "Collapse" : "Expand"}
          onClick={() => setExpanded(!expanded)}
        >
          <DesktopIcon name={expanded ? "Minimize2" : "Maximize2"} />
        </IconButton>
      }
      onKeyDownCapture={(event) => {
        if (
          !matchesShortcut(event.nativeEvent, "create-submit") ||
          event.nativeEvent.isComposing ||
          event.keyCode === 229
        )
          return;
        // Rich/source editors and nested choice lists own their key first.
        if (
          (event.target as HTMLElement).closest(
            ".create-description, [cmdk-root]",
          )
        )
          return;
        event.preventDefault();
        event.stopPropagation();
        void submit();
      }}
      primaryLabel={primaryLabel}
      primaryShortcut="create-submit"
      footerLeading={
        <label className="create-more">
          <Switch
            checked={createMore}
            onCheckedChange={setCreateMore}
            disabled={fieldsLocked}
            aria-label="Create more"
          />
          <span>Create more</span>
        </label>
      }
      blockedReason={blockedReason}
      // Results and restored drafts live in the note slot, so nothing is
      // inserted into the form (list C-05, C-06).
      footerNote={
        announcement ? (
          `${announcement}.`
        ) : draft.restored ? (
          <>
            Draft restored ·{" "}
            <Button
              type="button"
              variant="link"
              size="inline"
              aria-label="Discard draft"
              disabled={fieldsLocked || hasSubmission}
              onClick={() => {
                update({
                  title: "",
                  body: "",
                  notes: [],
                  filled: undefined,
                  restored: false,
                });
                setEditorGeneration((value) => value + 1);
                titleRef.current?.focus();
              }}
            >
              Discard
            </Button>
          </>
        ) : undefined
      }
      onSubmit={() => void submit()}
      returnFocus={triggerRef}
      busy={pending}
      preventDismiss={!!completedCreation}
    >
      <div className="create-form">
        <fieldset disabled={fieldsLocked} className="contents">
          <Field data-disabled={fieldsLocked}>
            <FieldLabel htmlFor="create-title" className="sr-only">
              Title
            </FieldLabel>
            {/* One line of text that wraps: Return still creates the ticket. */}
            <Textarea
              id="create-title"
              data-variant="ticket-title"
              rows={1}
              ref={titleRef}
              autoFocus
              placeholder="Ticket title"
              maxLength={TITLE_MAX_LENGTH}
              disabled={fieldsLocked}
              value={draft.title}
              onChange={(event) =>
                update({ title: event.target.value.replace(/[\r\n]+/g, " ") })
              }
              onKeyDown={(event) => {
                if (
                  event.key !== "Enter" ||
                  event.ctrlKey ||
                  event.metaKey ||
                  event.nativeEvent.isComposing
                )
                  return;
                event.preventDefault();
                event.currentTarget.form?.requestSubmit();
              }}
            />
          </Field>
          <Field data-disabled={fieldsLocked}>
            <FieldTitle className="sr-only">Description</FieldTitle>
            <div
              // The editor owns its keys (Enter, slash menu, IME, Escape,
              // CodeMirror bindings), so they stop here. The one exception is
              // a Cmd/Ctrl+Enter that the rich editor left unhandled: it
              // creates the ticket. Nested UI (slash menu, link field, source
              // editors) handles or ignores it first, so it never reaches here
              // as an unhandled rich-editor event.
              className="create-description"
              onKeyDown={(event) => {
                if (
                  event.key === "Enter" &&
                  event.ctrlKey !== event.metaKey &&
                  !event.shiftKey &&
                  !event.altKey &&
                  !event.defaultPrevented &&
                  !event.nativeEvent.isComposing &&
                  event.keyCode !== 229 &&
                  (event.target as HTMLElement).closest(".rich-document")
                ) {
                  event.preventDefault();
                  event.currentTarget.closest("form")?.requestSubmit();
                }
                event.stopPropagation();
              }}
            >
              <LazyMarkdownEditor
                key={editorGeneration}
                recoveryOwner="new-ticket"
                label="Description"
                placeholder="Add a description or type / for blocks"
                contentClassName="q-scroll"
                readOnly={fieldsLocked}
                // The quick-composer chrome: its controls are always in
                // place, so focusing the field never moves the form (C-04).
                value={draft.body}
                onChange={(body) => update({ body, bodyFromType: undefined })}
              />
            </div>
          </Field>
          <div
            className="create-properties"
            role="group"
            aria-label="Initial properties"
          >
            {(types.length > 0 || chosenTypeId) && (
              <DraftPropertyPicker
                label="Type"
                {...(!chosenTypeId && { buttonText: "Type" })}
                display={
                  chosenType?.name ??
                  (chosenTypeId ? "Unavailable type" : "No type")
                }
                icon={
                  chosenType ? (
                    <TicketTypeMark type={chosenType} iconOnly />
                  ) : (
                    <DesktopIcon name="Shapes" size={14} />
                  )
                }
                selected={chosenTypeId ?? ""}
                disabled={fieldsLocked}
                options={ticketTypeChoices(types).map((choice) => {
                  // Says which Workflow the ticket would follow here.
                  const meta = workflowRead.value?.workflows.find(
                    ({ id }) =>
                      id !== EVERYDAY_WORKFLOW_ID &&
                      id === followedBy(draft.project, choice.value),
                  )?.name;
                  return meta ? { ...choice, meta } : choice;
                })}
                onSelect={(id) => {
                  if (id === (chosenTypeId ?? "")) return;
                  const next = types.find((type) => type.id === id);
                  setDraft((old) => old && draftOfType(old, next));
                }}
              />
            )}
            <DraftPropertyPicker
              label="Status"
              display={chosen?.name ?? draft.status}
              icon={
                <StatusIcon
                  status={chosen?.kind ?? draft.status}
                  own={ownStatus}
                  decorative
                />
              }
              selected={chosenId ?? draft.status}
              disabled={fieldsLocked}
              shortcut="ticket-status"
              onSelect={(id) => {
                const choice = choices.find((item) => item.id === id);
                if (choice)
                  update({
                    status: choice.kind,
                    projectStatus: choice.id.startsWith("builtin-")
                      ? undefined
                      : namedStatus(choice)?.id,
                    statusSpecified: true,
                  });
              }}
              options={choices.map((choice) => ({
                value: choice.id,
                label: choice.name,
                icon: (
                  <StatusIcon
                    status={choice.kind}
                    own={namedStatus(choice)}
                    decorative
                  />
                ),
              }))}
            />
            <DraftPropertyPicker
              label="Project"
              display={
                projects.find((project) => project.id === draft.project)
                  ?.name ?? "No project"
              }
              icon={<DesktopIcon name="Folder" size={14} />}
              selected={draft.project}
              disabled={fieldsLocked}
              shortcut="ticket-project"
              onSelect={(project) =>
                update({
                  project,
                  projectStatus: statusesFor(project)?.find(
                    ({ id }) => id === draft.projectStatus,
                  )?.id,
                })
              }
              options={[
                ...projects
                  .filter((project) => !project.archived)
                  .map((project) => ({
                    value: project.id,
                    label: project.name,
                    icon: <DesktopIcon name="Folder" size={14} />,
                  })),
                { value: "", label: "No project" },
              ]}
            />
            <DraftPropertyPicker
              label="Plan"
              display={
                plans.find((plan) => plan.id === draft.plan)?.name ?? "No Plan"
              }
              icon={<DesktopIcon name="Layers" size={14} />}
              selected={draft.plan}
              disabled={fieldsLocked}
              shortcut="ticket-plan"
              onSelect={(plan) => update({ plan })}
              options={[
                ...plans
                  .filter((plan) => !plan.archived)
                  .map((plan) => ({
                    value: plan.id,
                    label: plan.name,
                    icon: <DesktopIcon name="Layers" size={14} />,
                  })),
                { value: "", label: "No Plan" },
              ]}
            />
            <DraftPropertyPicker
              label="Tags"
              display={draft.tags.join(", ")}
              icon={<DesktopIcon name="Tags" size={14} />}
              selected={tagChoices
                .filter((option) => option.selected)
                .map((option) => option.value)}
              disabled={fieldsLocked}
              shortcut="ticket-tags"
              options={tagChoices.map((option) => ({
                ...option,
                icon: (
                  <TagChoiceIcon
                    size="picker"
                    color={option.color ?? "neutral"}
                    icon={option.artwork ?? null}
                    empty={
                      option.change.kind === "group" &&
                      option.change.next === null
                    }
                  />
                ),
              }))}
              {...(!tagRead.vocabulary && {
                notice: tagRead.error ? (
                  <span>
                    {tagRead.error}{" "}
                    <Button
                      type="button"
                      variant="link"
                      size="inline"
                      onClick={tagRead.retry}
                    >
                      Retry
                    </Button>
                  </span>
                ) : (
                  "Loading tags…"
                ),
              })}
              onSelect={(value) => {
                const choice = tagChoices.find(
                  (option) => option.value === value,
                )?.change;
                if (!choice) return;
                if (choice.kind === "group") {
                  const members = new Set(
                    tagRead.vocabulary?.tags
                      .filter((tag) => tag.group_id === choice.group.id)
                      .map((tag) => tag.name),
                  );
                  const tags = draft.tags.filter((tag) => !members.has(tag));
                  if (choice.next) tags.push(choice.next.name);
                  update({ tags });
                } else {
                  update({
                    tags: choice.removing
                      ? draft.tags.filter((tag) => tag !== choice.name)
                      : [...draft.tags, choice.name],
                  });
                }
              }}
              {...(tagRead.vocabulary && {
                onCreate: (value: string) => {
                  const tag = value.trim().toLowerCase();
                  if (tag && !draft.tags.includes(tag))
                    update({ tags: [...draft.tags, tag] });
                },
              })}
            />
            <DraftBlockerPicker
              values={draft.blockers ?? []}
              disabled={fieldsLocked}
              onChange={(blockers) => update({ blockers })}
            />
            {placedFields.map((field) => (
              <DraftFieldControl
                key={field.id}
                field={field}
                value={fieldValues[field.id]}
                disabled={fieldsLocked}
                onChange={(value) =>
                  setDraft(
                    (current) =>
                      current && {
                        ...current,
                        fields: { ...current.fields, [field.id]: value },
                      },
                  )
                }
              />
            ))}
          </div>
          {starter && starterName ? (
            <p className="text-caption text-muted-foreground">
              Follows {starter.workflow}. Starts at {starter.step}, where{" "}
              {starterName} starts by itself.
            </p>
          ) : (
            chosenType?.agent_id &&
            agents && (
              <p className="text-ui text-muted-foreground">
                Assigned to {defaultAgent?.name || "an unavailable Agent"}.
              </p>
            )
          )}
        </fieldset>
        {error && (
          <FailureAlert ref={errorRef} size="compact" failure={error} />
        )}
        {hasSubmission &&
          pendingAction !== "Create ticket" &&
          !completedCreation &&
          (confirmNewTicket ? (
            <div className="flex flex-col gap-2">
              <p role="status">
                Your earlier ticket may already exist. Editing as a new ticket
                can create another one.
              </p>
              <div className="flex gap-2">
                <Button
                  type="button"
                  variant="ghost"
                  disabled={pending}
                  onClick={() => setConfirmNewTicket(false)}
                >
                  Keep retrying
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  disabled={pending}
                  onClick={() => void editAsNewTicket()}
                >
                  Edit as new ticket
                </Button>
              </div>
            </div>
          ) : (
            <Button
              type="button"
              variant="outline"
              disabled={pending}
              onClick={() => setConfirmNewTicket(true)}
            >
              Edit draft
            </Button>
          ))}
        <p className="sr-only" role="status" aria-live="polite">
          {announcement}
        </p>
      </div>
    </DialogShell>
  );
}
