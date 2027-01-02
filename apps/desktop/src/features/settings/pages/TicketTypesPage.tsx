import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import { Tooltip } from "@/components/ui/tooltip";
import { AgentFace } from "@/features/agents/AgentFace";
import { agentsRead } from "@/features/agents/reads";
import { useStatusLine } from "@/components/ui/use-status-line";
import { Plus } from "@/features/settings/icons";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { sectionMeta } from "@/features/settings/settings-sections";
import { TicketTypeDetails } from "@/features/ticket-types/TicketTypeDetails";
import { CompatibilityWarning, TagConversionOffer } from "./TagConversionOffer";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import { StatusMappingRows } from "@/features/workflow/StatusMappingRows";
import { selectedStatusMoves } from "@/features/workflow/status-moves";
import { statusesRead, visibleSteps } from "@/features/workflow/steps";
import { EVERYDAY, StepStrip } from "@/features/workflow/WorkflowDirectory";
import { TypeWorkflowChoices } from "./TypeWorkflowChoices";
import "@/features/workflow/workflow.css";
import "./ticket-types-page.css";
import {
  WorkflowDeviceWarnings,
  WorkflowSetupReview,
} from "@/features/workflow/WorkflowSetupReview";
import { useWorkflowChange } from "@/features/workflow/use-workflow-change";
import {
  EVERYDAY_WORKFLOW_ID,
  type StatusMoves,
} from "@/lib/api/workflow-contract";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  ticketTypesClient,
  type SetupChange,
  type SetupPreview,
  type SetupRequest,
  type TicketType,
  type TypeEntries,
} from "@/lib/api/ticket-types";
import type { Project } from "@/lib/api/client";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { plural } from "@/lib/format";
import {
  fillWorkflowSetup,
  useWorkflowCounts,
  useWorkflowSetup,
} from "@/lib/workspace-reads/workflow-setup";

type Review =
  | { kind: "create"; preview?: SetupPreview }
  | { kind: "delete" | "turn_back"; type: TicketType; preview?: SetupPreview };

function countLabel(count: number) {
  return `${count} ${count === 1 ? "ticket" : "tickets"}`;
}

export function TicketTypesPage({
  onOpenWorkflow,
  projects = [],
}: {
  onOpenWorkflow?: (id: string) => void;
  projects?: readonly Project[];
}) {
  const types = useWorkflowSetup();
  const counts = useWorkflowCounts(null);
  const statuses = useRead(statusesRead, null).value;
  const agents = useRead(agentsRead, null, {
    active:
      types.value?.ticket_types.some(({ agent_id }) => !!agent_id) ?? false,
  }).value;
  const wrote = useWrote();
  const line = useStatusLine();
  const [selected, setSelected] = useState<string | null>(null);
  const [returned, setReturned] = useState(false);
  const [review, setReview] = useState<Review | null>(null);
  const [name, setName] = useState("");
  const [workflowChoice, setWorkflowChoice] = useState(EVERYDAY_WORKFLOW_ID);
  const [workflowName, setWorkflowName] = useState("");
  const newWorkflowId = useRef<string | null>(null);
  const [moves, setMoves] = useState<StatusMoves>({});
  const follow = useWorkflowChange();
  const workflows = (types.value?.workflows ?? []).filter(
    ({ project_id }) => project_id === null,
  );
  const everyday = statuses ? visibleSteps(statuses) : [];
  const untyped = everyday.reduce((total, step) => total + step.tickets, 0);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const requestIds = useRef(new Map<string, string>());
  const newButton = useRef<HTMLButtonElement>(null);
  const moreButton = useRef<HTMLButtonElement>(null);
  const nameInput = useRef<HTMLInputElement>(null);
  const rowOpener = useRef<HTMLButtonElement | null>(null);
  const type = types.value?.ticket_types.find(({ id }) => id === selected);

  useLayoutEffect(() => {
    if (returned) (rowOpener.current ?? newButton.current)?.focus();
  }, [returned]);

  function openReview(next: Review) {
    setName("");
    setWorkflowChoice(EVERYDAY_WORKFLOW_ID);
    setWorkflowName("");
    newWorkflowId.current = null;
    setMoves({});
    setFailure(null);
    setReview(next);
  }

  function refresh(setup: NonNullable<typeof types.value>) {
    setSelected((id) =>
      setup.ticket_types.some((type) => type.id === id) ? id : null,
    );
    return wrote({ fills: [fillWorkflowSetup(setup)] });
  }

  async function changeSetup(request: SetupRequest) {
    // A retry after an uncertain bridge failure must replay the same write.
    const key = JSON.stringify(request);
    const id = requestIds.current.get(key) ?? crypto.randomUUID();
    requestIds.current.set(key, id);
    const answer = await ticketTypesClient.changeSetup(id, request);
    requestIds.current.delete(key);
    return answer;
  }

  function report(message: string, change: string) {
    const undoId = crypto.randomUUID();
    line.show({
      message,
      undo: async () => {
        const answer = await ticketTypesClient.undoSetup(undoId, change);
        await refresh(answer.setup);
        if (answer.skipped_tickets.length) {
          line.show({
            message: `Undone. ${countLabel(answer.skipped_tickets.length)} kept ${answer.skipped_tickets.length === 1 ? "its" : "their"} newer type.`,
            wrap: true,
          });
        }
      },
    });
  }

  async function apply(review: Review, changes: SetupChange[]) {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setFailure(null);
    try {
      const needsPreview =
        review.kind !== "create" ||
        types.value?.ticket_types.length === 0 ||
        workflowChoice === "new";
      let preview = review.preview;
      if (!preview && needsPreview) {
        preview = await ticketTypesClient.preview({ changes });
        if (
          review.kind !== "create" ||
          preview.requires_review ||
          preview.older_devices.length ||
          preview.inactive_devices.length
        ) {
          setReview({ ...review, preview });
          setMoves({});
          return;
        }
      }
      const answer = await changeSetup({
        changes,
        ...(preview && { basis: preview.basis }),
        ...(preview?.mappings.length && {
          moves: selectedStatusMoves(preview.mappings, moves),
        }),
      });
      if (answer.kind === "review") {
        setReview({ ...review, preview: answer });
        setMoves({});
        return;
      }
      void refresh(answer.setup);
      if (review.kind === "create") {
        const created = answer.setup.ticket_types.find(
          (type) => type.name === name.trim(),
        );
        if (created) setSelected(created.id);
      }
      setReview(null);
      report(
        review.kind === "create"
          ? `Created ${name.trim()}`
          : review.kind === "turn_back"
            ? `Turned ${review.type.name} back into a tag`
            : `Deleted ${review.type.name}`,
        answer.change,
      );
    } catch (reason) {
      setFailure(
        describeFailure(
          reason,
          review.kind === "create"
            ? "create the ticket type"
            : review.kind === "turn_back"
              ? "turn the ticket type back into a tag"
              : "delete the ticket type",
        ),
      );
    } finally {
      pending.current = false;
      setBusy(false);
    }
  }

  async function save(change: SetupChange, message: string) {
    const answer = await changeSetup({ changes: [change] });
    if (answer.kind === "review") {
      throw new Error(
        "The ticket type changed. Review the current settings and try again.",
      );
    }
    await refresh(answer.setup);
    report(message, answer.change);
  }

  // Only where every untyped ticket follows Everyday: a Project may have its own.
  const untypedFollowEveryday = !!types.value?.follows.every(
    ({ ticket_type_id, workflow_id }) =>
      ticket_type_id !== null || workflow_id === EVERYDAY_WORKFLOW_ID,
  );
  const keptWorkflow =
    review?.kind === "delete" &&
    review.type.workflow_id !== EVERYDAY_WORKFLOW_ID
      ? workflows.find(({ id }) => id === review.type.workflow_id)?.name
      : undefined;

  const meta = sectionMeta("ticket-types");
  const removing = !!review && review.kind !== "create";
  const turningBack = review?.kind === "turn_back";
  const hasPreview = review?.preview !== undefined;
  const pausedAutomations = review?.preview?.affected_automations ?? 0;
  const title = removing
    ? turningBack
      ? `Turn ${review.type.name} back into a tag?`
      : `Delete the type ${review.type.name}?`
    : "New ticket type";
  const submit = () => {
    if (!review) return;
    if (review.kind !== "create") {
      void apply(review, [
        {
          kind:
            review.kind === "turn_back"
              ? "turn_type_back_into_tag"
              : "delete_type",
          id: review.type.id,
        },
      ]);
      return;
    }
    const typeName = name.trim();
    if (!typeName) return;
    const changes: SetupChange[] = [
      { kind: "save_type", id: null, entries: { name: typeName } },
    ];
    if (workflowChoice === "new") {
      if (!workflowName.trim()) return;
      const id = (newWorkflowId.current ??= crypto.randomUUID());
      changes.push(
        { kind: "save_workflow", id, name: workflowName.trim() },
        {
          kind: "save_step",
          workflow: id,
          entries: { name: "Todo", kind: "Todo", start: true },
        },
        {
          kind: "save_step",
          workflow: id,
          entries: { name: "Done", kind: "Done" },
        },
        { kind: "follow", ticket_type: typeName, workflow: id },
      );
    } else if (workflowChoice !== EVERYDAY_WORKFLOW_ID) {
      changes.push({
        kind: "follow",
        ticket_type: typeName,
        workflow: workflowChoice,
      });
    }
    void apply(review, changes);
  };

  return (
    <>
      {type && (
        <TicketTypeDetails
          key={type.id}
          type={type}
          onBack={() => {
            setReturned(true);
            setSelected(null);
          }}
          onSave={(entries: TypeEntries) =>
            save(
              { kind: "save_type", id: type.id, entries },
              entries.name && entries.name !== type.name
                ? `Renamed ${type.name} to ${entries.name}`
                : `Updated ${type.name}`,
            )
          }
          onSaveFields={(field_ids) =>
            save(
              { kind: "set_type_fields", id: type.id, field_ids },
              `Updated fields for ${type.name}`,
            )
          }
          onDelete={() => {
            const next = { kind: "delete", type } as const;
            openReview(next);
            void apply(next, [{ kind: "delete_type", id: type.id }]);
          }}
          moreButton={moreButton}
          onTurnBack={() => {
            const next = { kind: "turn_back", type } as const;
            openReview(next);
            void apply(next, [
              { kind: "turn_type_back_into_tag", id: type.id },
            ]);
          }}
          workflows={types.value?.workflows ?? []}
          projects={projects.filter(({ archived }) => !archived)}
          follows={
            types.value?.follows.filter(
              ({ ticket_type_id }) => ticket_type_id === type.id,
            ) ?? []
          }
          onFollowInProject={(id, choice, label) => {
            const project = projects.find(
              ({ id: projectId }) => projectId === id,
            );
            if (!project) return;
            void follow.apply({
              request: {
                changes: [
                  {
                    kind: "follow_in_project",
                    project: id,
                    ticket_type: type.id,
                    choice,
                  },
                ],
              },
              title: `Change how ${type.name} works in ${project.name}?`,
              label,
              message: `Updated ${type.name} in ${project.name}`,
            });
          }}
          onFollow={(workflow, workflowName) =>
            void follow.apply({
              request: {
                changes: [{ kind: "follow", ticket_type: type.id, workflow }],
              },
              title: `Use ${workflowName} for ${type.name}?`,
              label: "Change workflow",
              message: `${type.name} now follows ${workflowName}`,
            })
          }
          {...(onOpenWorkflow && { onOpenWorkflow })}
        />
      )}
      <SettingsPage
        {...meta}
        hidden={!!type}
        focusTitle={!returned}
        endSlot={
          <Button
            ref={newButton}
            size="sm"
            variant="outline"
            disabled={!types.value}
            onClick={() => openReview({ kind: "create" })}
          >
            <Plus data-icon="inline-start" />
            New type
          </Button>
        }
      >
        {types.failure && (
          <FailureAlert
            failure={types.failure}
            onRetry={() => void types.retry()}
          />
        )}
        {counts.failure && (
          <FailureAlert
            failure={counts.failure}
            onRetry={() => void counts.retry()}
          />
        )}
        {types.value && (
          <TagConversionOffer
            offer={counts.value?.tag_conversion_offer}
            types={types.value.ticket_types}
            workflows={workflows}
            changeSetup={changeSetup}
            fallbackFocus={() => newButton.current}
            onApplied={(answer, count) => {
              void refresh(answer.setup);
              report(
                count === 1
                  ? "Turned 1 tag into a ticket type"
                  : `Turned ${count} tags into ticket types`,
                answer.change,
              );
            }}
          />
        )}
        {types.value &&
          (types.value.ticket_types.length ? (
            <SettingsList role="list" aria-label="Ticket types">
              {types.value.ticket_types.map((type) => {
                const agent = agents?.find(({ id }) => id === type.agent_id);
                const followed = workflows.find(
                  ({ id }) =>
                    id === type.workflow_id && id !== EVERYDAY_WORKFLOW_ID,
                );
                const followedName = followed?.name ?? EVERYDAY;
                return (
                  <SettingsRow
                    key={type.id}
                    className="ticket-types-row"
                    role="listitem"
                    leading={
                      <SettingsRowTile>
                        <TagChoiceIcon
                          color={type.color}
                          size="tile"
                          icon={
                            type.icon
                              ? { kind: "builtin", glyph: type.icon }
                              : null
                          }
                        />
                      </SettingsRowTile>
                    }
                    title={type.name}
                    description={type.about}
                    detail={
                      <span className="ticket-types-detail">
                        <span className="ticket-types-flow">
                          <small>{followedName}</small>
                          <StepStrip
                            name={followedName}
                            steps={
                              followed
                                ? followed.steps.map((step) => ({
                                    ...step,
                                    tickets: 0,
                                  }))
                                : everyday
                            }
                          />
                        </span>
                        <span className="ticket-types-agent">
                          {agent && (
                            <Tooltip content={agent.name}>
                              <span
                                role="img"
                                aria-label={`Default Agent, ${agent.name}`}
                              >
                                <AgentFace agent={agent} size={20} />
                              </span>
                            </Tooltip>
                          )}
                        </span>
                        <span className="ticket-types-count">
                          {counts.value &&
                            countLabel(counts.value.ticket_types[type.id] ?? 0)}
                        </span>
                      </span>
                    }
                    openLabel={`Open ${type.name}`}
                    onOpen={(button) => {
                      rowOpener.current = button;
                      setReturned(false);
                      setSelected(type.id);
                    }}
                  />
                );
              })}
            </SettingsList>
          ) : (
            <p className="text-muted-foreground text-sm">
              No ticket types yet.
            </p>
          ))}
        <p className="ticket-types-note mt-4 text-muted-foreground text-sm">
          A ticket has one type or none.
          {!!untyped && onOpenWorkflow && (
            <>
              {` ${plural(untyped, "ticket")} without a type ${untyped === 1 ? "follows" : "follow"} `}
              <Button
                variant="link"
                size="inline"
                className="align-baseline"
                onClick={() => onOpenWorkflow(EVERYDAY_WORKFLOW_ID)}
              >
                {EVERYDAY}
              </Button>
              .
            </>
          )}
        </p>
      </SettingsPage>

      {follow.review && (
        <WorkflowSetupReview
          key={follow.review.preview.basis}
          review={follow.review}
          busy={follow.busy}
          failure={follow.failure}
          onClose={follow.cancelReview}
          onSubmit={(moves) => {
            const review = follow.review;
            if (review)
              void follow.apply(review, { basis: review.preview.basis, moves });
          }}
          workflowName={(id) =>
            workflows.find((workflow) => workflow.id === id)?.name
          }
        />
      )}
      {review && (
        <DialogShell
          open
          onOpenChange={(open) => {
            if (!open) setReview(null);
          }}
          title={title}
          size={removing && !review.preview?.mappings.length ? "sm" : "md"}
          {...(removing &&
            !!review.preview?.mappings.length && {
              description: "Where each ticket goes",
            })}
          primaryLabel={
            removing
              ? failure && !hasPreview
                ? "Review tickets"
                : turningBack
                  ? "Turn back into a tag"
                  : "Delete type"
              : "Create type"
          }
          primaryVariant={removing ? "destructive" : "default"}
          {...(!removing && { initialFocus: nameInput })}
          resolveReturnFocus={() =>
            (removing ? moreButton.current : null) ?? newButton.current
          }
          blockedReason={
            removing
              ? hasPreview || failure
                ? null
                : "Review the affected tickets first."
              : !name.trim()
                ? "Enter a name for the ticket type."
                : workflowChoice === "new" && !workflowName.trim()
                  ? "Enter a workflow name."
                  : null
          }
          busy={busy}
          preventDismiss={busy}
          onSubmit={submit}
          error={failure && <FailureAlert failure={failure} size="compact" />}
        >
          {turningBack ? (
            <p className="text-sm">
              {!review.preview
                ? "Checking which tickets use this type…"
                : review.preview.affected_tickets
                  ? `${countLabel(review.preview.affected_tickets)} will use their original tags where available. Their other details stay.`
                  : "This type will be removed from the Workspace. Its original tags will be available on tickets again."}
            </p>
          ) : removing ? null : (
            <div className="grid gap-4">
              <label className="grid gap-2">
                <span className="type-label">Name</span>
                <Input
                  ref={nameInput}
                  value={name}
                  placeholder="Spike, Support request, Article…"
                  readOnly={busy}
                  onChange={(event) => {
                    setName(event.target.value);
                    setReview({ kind: "create" });
                    setFailure(null);
                  }}
                />
              </label>
              <TypeWorkflowChoices
                choices={[
                  {
                    id: EVERYDAY_WORKFLOW_ID,
                    name: "Everyday",
                    steps: everyday,
                  },
                  ...workflows
                    .filter(({ id }) => id !== EVERYDAY_WORKFLOW_ID)
                    .map(({ id, name, steps }) => ({
                      id,
                      name,
                      steps: steps.map((step) => ({ ...step, tickets: 0 })),
                    })),
                  { id: "new", name: "New workflow…" },
                ]}
                value={workflowChoice}
                disabled={busy}
                onChange={(choice) => {
                  setWorkflowChoice(choice);
                  setReview({ kind: "create" });
                  setFailure(null);
                }}
              />
              {workflowChoice === "new" && (
                <label className="grid gap-2">
                  <span className="type-label">Workflow name</span>
                  <Input
                    value={workflowName}
                    readOnly={busy}
                    onChange={(event) => {
                      setWorkflowName(event.target.value);
                      setReview({ kind: "create" });
                      setFailure(null);
                    }}
                  />
                </label>
              )}
            </div>
          )}
          {review.preview && (
            <>
              {!removing && workflowChoice === "new" ? (
                <WorkflowDeviceWarnings preview={review.preview} />
              ) : (
                <CompatibilityWarning preview={review.preview} />
              )}
              <StatusMappingRows
                mappings={review.preview.mappings}
                moves={moves}
                workflowName={(id) =>
                  workflows.find((workflow) => workflow.id === id)?.name
                }
                onChange={(key, value) =>
                  setMoves((previous) => ({ ...previous, [key]: value }))
                }
              />
            </>
          )}
          {removing && !turningBack && (
            <>
              <p className="text-sm">
                {!review.preview
                  ? "Checking which tickets use this type…"
                  : review.preview.affected_tickets
                    ? `${countLabel(review.preview.affected_tickets)} will have no type${untypedFollowEveryday ? " and follow Everyday" : ""}. Their text, fields and history stay.`
                    : "Tickets keep their other details. This type will be removed from the Workspace."}
              </p>
              {keptWorkflow && (
                <p className="text-sm">
                  The workflow {keptWorkflow} stays, so another type can use it.
                </p>
              )}
            </>
          )}
          {removing && pausedAutomations > 0 && (
            <p className="text-sm">
              {pausedAutomations === 1
                ? "1 Automation that uses this type will switch off."
                : `${pausedAutomations} Automations that use this type will switch off.`}
            </p>
          )}
        </DialogShell>
      )}
    </>
  );
}
