import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { sectionMeta } from "@/features/settings/settings-sections";
import type { Project } from "@/lib/api/client";
import {
  EVERYDAY_WORKFLOW_ID,
  type ProjectWorkflowEdit,
  type Workflow,
} from "@/lib/api/workflow-contract";
import {
  useWorkflowCounts,
  useWorkflowSetup,
} from "@/lib/workspace-reads/workflow-setup";
import { useRead } from "@/lib/workspace-reads/use-read";
import { statusesRead } from "./steps";
import { DeleteWorkflowDialog } from "./DeleteWorkflowDialog";
import { RenameWorkflowDialog } from "./RenameWorkflowDialog";
import { WorkflowMenu, type WorkflowAction } from "./WorkflowMenu";
import { WorkflowUsage, WorkflowUsageDetails } from "./WorkflowUsage";
import { WorkflowName } from "./WorkflowName";
import { FieldsStudio } from "./FieldsStudio";
import {
  NamedWorkflowEditor,
  type WorkflowEditorView,
} from "./NamedWorkflowEditor";
import { NewWorkflowDialog } from "./NewWorkflowDialog";
import { WorkflowSetupReview } from "./WorkflowSetupReview";
import { useWorkflowChange, type SetupOperation } from "./use-workflow-change";
import { ProjectWorkflowDirectory } from "./ProjectWorkflowDirectory";
import { ProjectWorkflowScopeDialog } from "./ProjectWorkflowScopeDialog";
import { StatusFlow } from "./StatusFlow";
import { EVERYDAY, WorkflowDirectory } from "./WorkflowDirectory";
import { WorkflowScopePicker } from "./WorkflowScopePicker";
import type {
  StatusFlowIntent,
  StatusReference,
  WorkflowDestination,
  WorkflowTab,
} from "./navigation";
import "./workflow.css";

type WorkflowDialog =
  | { action: "create"; source?: string | undefined }
  | { action: "rename" | "usage" | "delete"; id: string };

export function SettingsWorkflow({
  projects,
  initialTab = "statuses",
  initialField,
  initialStatusEdit,
  initialDestination,
  onInitialStatusEditConsumed,
}: {
  projects: Project[];
  initialTab?: WorkflowTab | undefined;
  initialField?: string | undefined;
  initialStatusEdit?: StatusFlowIntent | undefined;
  initialDestination?: WorkflowDestination | undefined;
  onInitialStatusEditConsumed?: (() => void) | undefined;
}) {
  const [tab, setTab] = useState<WorkflowTab>(initialTab);
  const [projectId, setProjectId] = useState<string | null>();
  const [everydayOpen, setEverydayOpen] = useState(
    initialStatusEdit !== undefined ||
      initialDestination?.id === EVERYDAY_WORKFLOW_ID,
  );
  const shell = useRef<HTMLDivElement>(null);
  const returnScroll = useRef(0);
  const everydayOpener = useRef<HTMLButtonElement>(null);
  const [namedView, setNamedView] = useState<WorkflowEditorView>();
  const [graphFits, setGraphFits] = useState(true);
  const [trial, setTrial] = useState<{ step?: string } | null>(null);
  const tryButton = useRef<HTMLButtonElement>(null);
  const addOpener = useRef<HTMLButtonElement>(null);
  const returning = useRef(false);
  const opening = useRef(!!initialDestination);
  const [returningId, setReturningId] = useState<string>();
  const [workspaceField, setWorkspaceField] = useState(initialField);
  const [workspaceStatusEdit, setWorkspaceStatusEdit] =
    useState(initialStatusEdit);
  const active = projects.filter(({ archived }) => !archived);
  const setup = useWorkflowSetup(tab === "statuses").value;
  const [keptOpen, setKeptOpen] = useState(false);
  const [scope, setScope] = useState<{
    workflow: Workflow;
    operation?: SetupOperation;
  }>();
  const workflows = setup?.workflows ?? [];
  const destinationProject =
    initialDestination?.projectId !== undefined
      ? initialDestination.projectId
      : (workflows.find(({ id }) => id === initialDestination?.id)
          ?.project_id ?? null);
  const effectiveProjectId =
    projectId === undefined ? destinationProject : projectId;
  const project = active.find(({ id }) => id === effectiveProjectId);
  const workspaceWorkflows = tab === "statuses" && !project;

  const [namedId, setNamedId] = useState(initialDestination?.id);
  const [dialog, setDialog] = useState<WorkflowDialog>();
  const [adding, setAdding] = useState(false);
  const dialogOpener = useRef<HTMLElement | null>(null);
  const operation = useWorkflowChange();
  const named =
    tab === "statuses"
      ? workflows.find(
          ({ id, project_id }) =>
            id === namedId &&
            id !== EVERYDAY_WORKFLOW_ID &&
            (project_id === null || project_id === project?.id),
        )
      : undefined;
  const everyday = workspaceWorkflows && everydayOpen && !named;
  const legacyHasRoutes = (
    project
      ? setup?.project_steps?.[project.id]
      : workflows.find(({ id }) => id === EVERYDAY_WORKFLOW_ID)?.steps
  )?.some(({ outcomes }) => outcomes?.length);
  const editorView =
    namedView ??
    (named || legacyHasRoutes ? (graphFits ? "graph" : "list") : "board");
  const directory = workspaceWorkflows && !named && !everydayOpen;
  const projectDirectory =
    tab === "statuses" &&
    !!project &&
    !named &&
    !keptOpen &&
    !!setup &&
    setup.follows.length > 0 &&
    !!setup.ticket_types.length;
  const hasNamedWorkflows = workflows.some(
    ({ id, project_id }) => id !== EVERYDAY_WORKFLOW_ID && project_id === null,
  );
  const counts = useWorkflowCounts(
    project?.id ?? null,
    projectDirectory ||
      named !== undefined ||
      (directory && hasNamedWorkflows) ||
      (dialog?.action === "usage" && dialog.id !== EVERYDAY_WORKFLOW_ID),
  ).value;
  useLayoutEffect(() => {
    const root = shell.current;
    const scroller = root?.closest<HTMLElement>(".settings-page");
    if ((everyday || named) && opening.current) {
      opening.current = false;
      if (scroller) scroller.scrollTop = 0;
      root?.querySelector("h1")?.focus({ preventScroll: true });
    }
    if ((directory || projectDirectory) && returning.current) {
      returning.current = false;
      if (scroller) scroller.scrollTop = returnScroll.current;
      (everydayOpener.current ?? root?.querySelector("h1"))?.focus({
        preventScroll: true,
      });
    }
  }, [directory, everyday, named, projectDirectory]);
  const sharing = projects.filter(
    ({ status_source }) => status_source === "workspace",
  );
  const everydayDefinition = workflows.find(
    ({ id }) => id === EVERYDAY_WORKFLOW_ID,
  );
  const everydayCounts = useRead(statusesRead, null, {
    active:
      everyday ||
      (dialog?.action === "usage" && dialog.id === EVERYDAY_WORKFLOW_ID),
  }).value;
  const dialogWorkflow =
    dialog && dialog.action !== "create"
      ? workflows.find(({ id }) => id === dialog.id)
      : undefined;
  const reach = sharing.length
    ? `Used by ${new Intl.ListFormat().format([...sharing.map(({ name, archived }) => (archived ? `${name} (archived)` : name)), "tickets without a Project"])}.`
    : "Only tickets without a Project use these statuses.";

  function totalFor(id: string) {
    if (id === EVERYDAY_WORKFLOW_ID)
      return everydayCounts?.statuses.reduce(
        (total, status) => total + status.tickets,
        0,
      );
    const workflow = workflows.find((item) => item.id === id);
    return workflow && counts
      ? workflow.steps.reduce(
          (total, step) => total + (counts.steps[step.id] ?? 0),
          0,
        )
      : undefined;
  }

  function workflowReach(id: string) {
    const relevant =
      setup?.follows.filter(({ workflow_id }) => workflow_id === id) ?? [];
    const names = projects
      .filter(({ id }) => relevant.some(({ project_id }) => project_id === id))
      .map(({ name }) => name);
    if (relevant.some(({ project_id }) => project_id === null))
      names.push("tickets without a Project");
    return names.length
      ? `Used by ${new Intl.ListFormat().format(names)}.`
      : "Future tickets that follow this workflow use the change.";
  }

  function scopedApply(next: SetupOperation) {
    if (project && named?.project_id === null) {
      setScope({ workflow: named, operation: next });
      return Promise.resolve();
    }
    return operation.apply(next);
  }

  function copyHere() {
    if (!project || !scope) return;
    const edits: ProjectWorkflowEdit[] =
      scope.operation?.request.changes.flatMap(
        (change): ProjectWorkflowEdit[] => {
          switch (change.kind) {
            case "save_step":
              return [
                {
                  kind: "save_step",
                  id: change.id ?? null,
                  entries: change.entries,
                },
              ];
            case "delete_step":
              return [{ kind: "delete_step", id: change.id }];
            case "order_steps":
              return [{ kind: "order_steps", steps: change.steps }];
            case "save_workflow":
              return typeof change.name === "string"
                ? [{ kind: "rename", name: change.name }]
                : [];
            default:
              return [];
          }
        },
      ) ?? [];
    if (
      scope.operation &&
      edits.length !== scope.operation.request.changes.length
    ) {
      return;
    }
    const workflow = scope.workflow;
    setScope(undefined);
    void operation.apply({
      request: {
        changes: [
          {
            kind: "copy_project_workflow",
            project: project.id,
            workflow: workflow.id,
            edits,
          },
        ],
      },
      title: `Give ${project.name} its own copy?`,
      label: `Give ${project.name} its own copy`,
      message: `${project.name} now has its own ${workflow.name}`,
      onApplied: (setup) => {
        const copy = setup.workflows.find(
          ({ project_id, copy_of }) =>
            project_id === project.id && copy_of === workflow.id,
        );
        if (copy) openEditor(copy.id);
        setAdding(false);
      },
    });
  }

  function restoreWorkspace(workflow?: string) {
    if (!project) return;
    const name =
      workflows.find(({ id }) => id === workflow)?.name ?? "workflows";
    void operation.apply({
      request: {
        changes: [
          workflow
            ? {
                kind: "restore_workspace_workflow",
                project: project.id,
                workflow,
              }
            : { kind: "use_workspace_workflows", project: project.id },
        ],
      },
      title: workflow
        ? `Use the Workspace’s ${name} in ${project.name}?`
        : `Use the Workspace’s ${name}?`,
      label: `Use the Workspace’s ${name}`,
      message: `${project.name} uses the Workspace’s ${name}`,
      onApplied: () => {
        returning.current = true;
        setNamedId(undefined);
        setKeptOpen(false);
      },
    });
  }

  function openEditor(id: string, last?: StatusReference) {
    setNamedView(undefined);
    setTrial(null);
    setGraphFits(true);
    returnScroll.current =
      shell.current?.closest<HTMLElement>(".settings-page")?.scrollTop ?? 0;
    opening.current = true;
    if (id === EVERYDAY_WORKFLOW_ID) {
      setKeptOpen(true);
      setWorkspaceStatusEdit(
        last ? { action: "insert", step: last } : undefined,
      );
      setEverydayOpen(true);
    } else setNamedId(id);
  }

  function activate(
    id: string,
    action: WorkflowAction,
    button: HTMLButtonElement | null,
    last?: StatusReference,
  ) {
    if (action === "add") {
      if (id !== named?.id) openEditor(id, last);
      if (id !== EVERYDAY_WORKFLOW_ID) {
        addOpener.current = button;
        setAdding(true);
      }
      return;
    }
    dialogOpener.current = button;
    operation.cancelReview();
    setDialog(
      action === "copy" ? { action: "create", source: id } : { action, id },
    );
  }

  function resolveReturnFocus() {
    return dialogOpener.current?.isConnected
      ? dialogOpener.current
      : (shell.current?.querySelector("h1") ?? null);
  }

  return (
    <div
      className="wf-settings"
      ref={shell}
      data-directory={directory || projectDirectory || undefined}
    >
      <SettingsPage
        {...sectionMeta("workflow")}
        group="Settings"
        compactHeader
        title={
          named ? (
            <WorkflowName
              key={named.id}
              workflow={named}
              displayName={
                named.project_id && project
                  ? `${project.name}’s own ${named.name}`
                  : named.name
              }
              operation={{ ...operation, apply: scopedApply }}
            />
          ) : everyday ? (
            EVERYDAY
          ) : project && keptOpen ? (
            project.status_source === "built_in" ? (
              "Built-in statuses"
            ) : project.status_source === "private" ? (
              "Project statuses"
            ) : (
              EVERYDAY
            )
          ) : undefined
        }
        {...((everyday || named || keptOpen) && {
          drillIn: {
            parent: "Workflow",
            onBack: () => {
              returning.current = true;
              setReturningId(named?.id);
              setEverydayOpen(false);
              setKeptOpen(false);
              setNamedId(undefined);
              setTrial(null);
              setAdding(false);
            },
          },
        })}
        endSlot={
          named ? (
            <>
              {!project && (
                <WorkflowUsage
                  workflow={named}
                  types={setup?.ticket_types ?? []}
                  projects={projects}
                  total={totalFor(named.id)}
                />
              )}
              {named.steps.some(({ start }) => start) && (
                <Button
                  ref={tryButton}
                  variant="outline"
                  size="sm"
                  aria-label="Try it"
                  aria-pressed={trial !== null}
                  onClick={() => setTrial(trial ? null : {})}
                >
                  <DesktopIcon name="Play" size={14} /> Try it
                </Button>
              )}
              {project && (
                <WorkflowMenu
                  name={named.name}
                  project={project.name}
                  onAction={(action, button) =>
                    activate(named.id, action, button)
                  }
                />
              )}
              {project ? (
                named.project_id === project.id && named.copy_of ? (
                  <Button
                    size="sm"
                    variant="outline"
                    className="h-auto whitespace-normal text-start"
                    onClick={() => restoreWorkspace(named.copy_of ?? undefined)}
                  >
                    Use the Workspace’s{" "}
                    {workflows.find(({ id }) => id === named.copy_of)?.name ??
                      "workflows"}
                  </Button>
                ) : named.project_id === null &&
                  named.steps.length > 0 &&
                  !workflows.some(
                    ({ project_id, copy_of }) =>
                      project_id === project.id && copy_of === named.id,
                  ) ? (
                  <Button
                    size="sm"
                    variant="outline"
                    className="h-auto whitespace-normal text-start"
                    onClick={() => setScope({ workflow: named })}
                  >
                    Give {project.name} its own copy
                  </Button>
                ) : undefined
              ) : (
                <WorkflowMenu
                  name={named.name}
                  onAction={(action, button) =>
                    activate(named.id, action, button)
                  }
                />
              )}
            </>
          ) : directory ? (
            <Button
              variant="outline"
              size="sm"
              onClick={(event) => {
                dialogOpener.current = event.currentTarget;
                setDialog({ action: "create" });
              }}
            >
              <DesktopIcon name="Plus" size={14} />
              <span className="max-sm:sr-only">New workflow</span>
            </Button>
          ) : everyday && everydayDefinition ? (
            <WorkflowUsage
              workflow={everydayDefinition}
              types={setup?.ticket_types ?? []}
              projects={projects}
              total={totalFor(everydayDefinition.id)}
            />
          ) : everyday ? (
            <p className="wf-workspace-reach" aria-live="polite">
              {reach}
            </p>
          ) : undefined
        }
        titleAccessory={
          <WorkflowScopePicker
            projects={active}
            project={project}
            onSelect={(id) => {
              setWorkspaceField(undefined);
              setWorkspaceStatusEdit(undefined);
              setEverydayOpen(false);
              setNamedId(undefined);
              setAdding(false);
              setKeptOpen(false);
              setProjectId(id ?? null);
            }}
          />
        }
        headerAction={
          named || everyday || keptOpen ? (
            <SegmentedControl
              aria-label="Workflow view"
              variant="section"
              value={editorView}
              onValueChange={setNamedView}
              options={[
                {
                  value: "graph",
                  label: "Graph",
                  icon: <DesktopIcon name="Workflow" />,
                },
                {
                  value: "focus",
                  label: "Focus",
                  icon: <DesktopIcon name="Scan" />,
                },
                {
                  value: "list",
                  label: "List",
                  icon: <DesktopIcon name="List" />,
                },
                {
                  value: "board",
                  label: "Board",
                  icon: <DesktopIcon name="Columns3" />,
                },
              ]}
            />
          ) : (
            <SegmentedControl
              aria-label="Workflow section"
              variant="section"
              value={tab}
              onValueChange={setTab}
              options={[
                { value: "statuses", label: "Workflows" },
                { value: "fields", label: "Fields" },
              ]}
            />
          )
        }
      >
        {directory ? (
          <WorkflowDirectory
            opener={everydayOpener}
            restoreOpenerFor={returningId}
            workflows={workflows}
            projects={projects}
            types={setup?.ticket_types ?? []}
            counts={counts?.steps}
            onOpenWorkflow={openEditor}
            onWorkflowAction={activate}
            onOpen={() => openEditor(EVERYDAY_WORKFLOW_ID)}
            reach={
              !hasNamedWorkflows && (
                <p className="wf-directory-note" aria-live="polite">
                  {reach}
                </p>
              )
            }
          />
        ) : projectDirectory ? (
          <ProjectWorkflowDirectory
            project={project}
            setup={setup}
            counts={counts?.steps}
            opener={everydayOpener}
            restoreOpenerFor={returningId}
            onOpen={openEditor}
            onCopy={(workflow) => setScope({ workflow })}
            onRestore={(workflow) => {
              if (workflow.copy_of) restoreWorkspace(workflow.copy_of);
            }}
            onUseWorkspace={() => restoreWorkspace()}
            onOpenKept={() => setKeptOpen(true)}
          />
        ) : named ? (
          <NamedWorkflowEditor
            key={named.id}
            workflow={named}
            projects={projects}
            counts={counts?.steps}
            addOpener={addOpener}
            countProject={project?.id ?? named.project_id}
            scopePending={!!scope}
            view={editorView}
            onGraphFit={setGraphFits}
            trial={trial}
            setTrial={setTrial}
            tryButton={tryButton}
            routes={setup?.routes ?? {}}
            exampleType={setup?.ticket_types.find(({ id }) =>
              setup.follows.some(
                (follow) =>
                  follow.ticket_type_id === id &&
                  follow.project_id === (project?.id ?? null) &&
                  follow.workflow_id === named.id,
              ),
            )}
            adding={adding}
            onAdding={setAdding}
            operation={{ ...operation, apply: scopedApply }}
            initiallyOpen={
              named.id === initialDestination?.id
                ? initialDestination.step
                : undefined
            }
          />
        ) : tab === "statuses" ? (
          <div className="auto-editor wf-settings-status-flow">
            <StatusFlow
              key={project?.id ?? "workspace"}
              project={project}
              projects={projects}
              view={everyday || keptOpen ? editorView : "board"}
              onGraphFit={setGraphFits}
              opened={everyday ? initialDestination?.step : undefined}
              initialIntent={project ? undefined : workspaceStatusEdit}
              onIntentConsumed={
                project
                  ? undefined
                  : () => {
                      setWorkspaceStatusEdit(undefined);
                      onInitialStatusEditConsumed?.();
                    }
              }
              showOwnership
              onWorkspaceStatuses={(intent) => {
                setWorkspaceStatusEdit(intent);
                setEverydayOpen(true);
                setProjectId(null);
              }}
            />
          </div>
        ) : (
          <FieldsStudio
            key={project?.id ?? "workspace"}
            project={project}
            projects={projects}
            initialField={project ? undefined : workspaceField}
            onWorkspaceFields={(field) => {
              setWorkspaceField(field);
              setProjectId(null);
            }}
          />
        )}
      </SettingsPage>
      {project && scope && (
        <ProjectWorkflowScopeDialog
          project={project.name}
          workflow={scope.workflow.name}
          copying={!scope.operation}
          reach={workflowReach(scope.workflow.id)}
          onClose={() => setScope(undefined)}
          onEveryone={() => {
            if (scope.operation) void operation.apply(scope.operation);
            setScope(undefined);
          }}
          onProject={copyHere}
        />
      )}
      {dialog?.action === "create" && (
        <NewWorkflowDialog
          open={!operation.review}
          initialSource={dialog.source}
          resolveReturnFocus={resolveReturnFocus}
          workflows={workflows.filter(({ project_id }) => project_id === null)}
          failure={operation.failure}
          busy={operation.busy}
          onClose={() => setDialog(undefined)}
          onCreate={(name, from) =>
            void operation.apply({
              request: {
                changes: [
                  { kind: "save_workflow", name, ...(from && { from }) },
                ],
              },
              title: `Create ${name}?`,
              label: "Create workflow",
              message: `Created ${name}`,
              onApplied: (setup) => {
                const created = setup.workflows.find(
                  (item) =>
                    item.name === name &&
                    item.id !== EVERYDAY_WORKFLOW_ID &&
                    item.project_id === null,
                );
                setDialog(undefined);
                if (created) {
                  opening.current = true;
                  setNamedId(created.id);
                }
              },
            })
          }
        />
      )}
      {dialog?.action === "delete" && dialogWorkflow && (
        <DeleteWorkflowDialog
          open={!operation.review}
          workflow={dialogWorkflow}
          resolveReturnFocus={resolveReturnFocus}
          workflows={workflows}
          types={setup?.ticket_types ?? []}
          busy={operation.busy}
          failure={operation.failure}
          onClose={() => setDialog(undefined)}
          onDelete={(replacement) =>
            void operation.apply({
              request: {
                changes: [
                  {
                    kind: "delete_workflow",
                    id: dialogWorkflow.id,
                    types_follow: replacement,
                  },
                ],
              },
              title: `Delete ${dialogWorkflow.name}?`,
              label: "Delete workflow",
              message: `Deleted ${dialogWorkflow.name}`,
              destructive: true,
              onApplied: () => {
                setDialog(undefined);
                if (named?.id === dialogWorkflow.id) {
                  setNamedId(undefined);
                  setReturningId(undefined);
                  returning.current = true;
                }
              },
            })
          }
        />
      )}
      {dialog?.action === "rename" && dialogWorkflow && (
        <RenameWorkflowDialog
          name={dialogWorkflow.name}
          busy={operation.busy}
          failure={operation.failure}
          resolveReturnFocus={resolveReturnFocus}
          onClose={() => setDialog(undefined)}
          onRename={(name) =>
            void operation.apply({
              request: {
                changes: [
                  { kind: "save_workflow", id: dialogWorkflow.id, name },
                ],
              },
              title: `Rename ${dialogWorkflow.name}`,
              label: "Rename",
              message: `Renamed ${dialogWorkflow.name} to ${name}`,
              onApplied: () => setDialog(undefined),
            })
          }
        />
      )}
      {dialog?.action === "usage" && dialogWorkflow && (
        <DialogShell
          open
          title={`Who uses ${dialogWorkflow.name}?`}
          size="sm"
          primaryLabel={null}
          blockedReason={null}
          onSubmit={() => {}}
          cancelLabel="Close"
          showClose={false}
          resolveReturnFocus={resolveReturnFocus}
          onOpenChange={(open) => {
            if (!open) setDialog(undefined);
          }}
        >
          <WorkflowUsageDetails
            workflow={dialogWorkflow}
            projects={projects}
            types={setup?.ticket_types ?? []}
            total={totalFor(dialogWorkflow.id)}
          />
        </DialogShell>
      )}
      {operation.review && (
        <WorkflowSetupReview
          key={operation.review.preview.basis}
          review={operation.review}
          busy={operation.busy}
          failure={operation.failure}
          onClose={operation.cancelReview}
          onSubmit={(moves) => {
            const review = operation.review;
            if (review)
              void operation.apply(review, {
                basis: review.preview.basis,
                moves,
              });
          }}
          workflowName={(id) =>
            workflows.find((workflow) => workflow.id === id)?.name
          }
        >
          {operation.review.request.changes.map((change) => {
            if (change.kind !== "restore_workspace_workflow") return null;
            const local = workflows.find(
              ({ project_id, copy_of }) =>
                project_id === change.project && copy_of === change.workflow,
            );
            const original = workflows.find(({ id }) => id === change.workflow);
            const project = active.find(({ id }) => id === change.project);
            if (!local || !project) return null;
            const localSteps = local.steps.filter(
              ({ name, kind }) =>
                !original?.steps.some(
                  (step) => step.name === name && step.kind === kind,
                ),
            );
            return (
              <div key={local.id} className="grid gap-2">
                <p>
                  {project.name}’s copy and all of its step settings will be
                  removed.
                </p>
                {localSteps.length > 0 && (
                  <div>
                    <p className="font-medium">Steps only in this copy</p>
                    <p>
                      {new Intl.ListFormat().format(
                        localSteps.map(({ name }) => name),
                      )}
                    </p>
                  </div>
                )}
                <p>Undo brings back {project.name}’s copy.</p>
                <p>No Agent starts because of this change.</p>
              </div>
            );
          })}
        </WorkflowSetupReview>
      )}
    </div>
  );
}
