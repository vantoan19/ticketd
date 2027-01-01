import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { sectionMeta } from "@/features/settings/settings-sections";
import type { Project } from "@/lib/api/client";
import { EVERYDAY_WORKFLOW_ID } from "@/lib/api/workflow-contract";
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
import { NamedWorkflowEditor } from "./NamedWorkflowEditor";
import { NewWorkflowDialog } from "./NewWorkflowDialog";
import { WorkflowSetupReview } from "./WorkflowSetupReview";
import { useWorkflowChange } from "./use-workflow-change";
import { StatusFlow, type WorkflowView } from "./StatusFlow";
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
  const [projectId, setProjectId] = useState<string>();
  const [everydayOpen, setEverydayOpen] = useState(
    initialStatusEdit !== undefined ||
      initialDestination?.id === EVERYDAY_WORKFLOW_ID,
  );
  const shell = useRef<HTMLDivElement>(null);
  const returnScroll = useRef(0);
  const everydayOpener = useRef<HTMLButtonElement>(null);
  const [view, setView] = useState<WorkflowView>("board");
  const returning = useRef(false);
  const opening = useRef(!!initialDestination);
  const returningId = useRef<string | undefined>(undefined);
  const [workspaceField, setWorkspaceField] = useState(initialField);
  const [workspaceStatusEdit, setWorkspaceStatusEdit] =
    useState(initialStatusEdit);
  const active = projects.filter(({ archived }) => !archived);
  const project = active.find(({ id }) => id === projectId);
  const workspaceWorkflows = tab === "statuses" && !project;
  const setup = useWorkflowSetup(workspaceWorkflows).value;
  const workflows = setup?.workflows ?? [];
  const [namedId, setNamedId] = useState(initialDestination?.id);
  const [dialog, setDialog] = useState<WorkflowDialog>();
  const [adding, setAdding] = useState(false);
  const dialogOpener = useRef<HTMLElement | null>(null);
  const operation = useWorkflowChange();
  const named = workspaceWorkflows
    ? workflows.find(({ id }) => id === namedId && id !== EVERYDAY_WORKFLOW_ID)
    : undefined;
  const everyday = workspaceWorkflows && everydayOpen && !named;
  const directory = workspaceWorkflows && !named && !everydayOpen;
  const hasNamedWorkflows = workflows.some(
    ({ id, project_id }) => id !== EVERYDAY_WORKFLOW_ID && project_id === null,
  );
  const counts = useWorkflowCounts(
    null,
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
    if (directory && returning.current) {
      returning.current = false;
      if (scroller) scroller.scrollTop = returnScroll.current;
      (everydayOpener.current ?? root?.querySelector("h1"))?.focus({
        preventScroll: true,
      });
    }
  }, [directory, everyday, named]);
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

  function openEditor(id: string, last?: StatusReference) {
    returnScroll.current =
      shell.current?.closest<HTMLElement>(".settings-page")?.scrollTop ?? 0;
    opening.current = true;
    if (id === EVERYDAY_WORKFLOW_ID) {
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
      if (id !== EVERYDAY_WORKFLOW_ID) setAdding(true);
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
      data-directory={directory || undefined}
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
              operation={operation}
            />
          ) : everyday ? (
            EVERYDAY
          ) : undefined
        }
        {...((everyday || named) && {
          drillIn: {
            parent: "Workflow",
            onBack: () => {
              returning.current = true;
              returningId.current = named?.id;
              setEverydayOpen(false);
              setNamedId(undefined);
              setAdding(false);
            },
          },
        })}
        endSlot={
          named ? (
            <>
              <WorkflowUsage
                workflow={named}
                types={setup?.ticket_types ?? []}
                projects={projects}
                total={totalFor(named.id)}
              />
              <WorkflowMenu
                name={named.name}
                onAction={(action, button) =>
                  activate(named.id, action, button)
                }
              />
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
              setProjectId(id);
            }}
          />
        }
        headerAction={
          everyday || named ? (
            <SegmentedControl
              aria-label="Workflow view"
              variant="section"
              value={view}
              onValueChange={setView}
              options={[
                { value: "list", label: "List" },
                { value: "board", label: "Board" },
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
            restoreOpenerFor={returningId.current}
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
        ) : named ? (
          <NamedWorkflowEditor
            key={named.id}
            workflow={named}
            projects={projects}
            counts={counts?.steps}
            view={view}
            adding={adding}
            onAdding={setAdding}
            operation={operation}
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
              view={everyday ? view : "board"}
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
                setProjectId(undefined);
              }}
            />
          </div>
        ) : (
          <>
            <p className="wf-scope-note">
              {project
                ? `Placement changes apply only to ${project.name}. Workspace field definitions are shared.`
                : "Workspace fields are available to tickets with or without a Project."}
            </p>
            <FieldsStudio
              key={project?.id ?? "workspace"}
              project={project}
              projects={projects}
              initialField={project ? undefined : workspaceField}
              onWorkspaceFields={(field) => {
                setWorkspaceField(field);
                setProjectId(undefined);
              }}
            />
          </>
        )}
      </SettingsPage>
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
                  returningId.current = undefined;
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
        />
      )}
    </div>
  );
}
