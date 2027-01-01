import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { sectionMeta } from "@/features/settings/settings-sections";
import type { Project } from "@/lib/api/client";
import { EVERYDAY_WORKFLOW_ID } from "@/lib/api/workflow-contract";
import {
  useWorkflowCounts,
  useWorkflowSetup,
} from "@/lib/workspace-reads/workflow-setup";
import { DeleteWorkflowDialog } from "./DeleteWorkflowDialog";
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
  WorkflowDestination,
  WorkflowTab,
} from "./navigation";
import "./workflow.css";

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
  const [creating, setCreating] = useState(false);
  const [deleting, setDeleting] = useState(false);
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
    named !== undefined || (directory && hasNamedWorkflows),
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
        drillIn={
          everyday || named
            ? {
                parent: "Workflow",
                onBack: () => {
                  returning.current = true;
                  returningId.current = named?.id;
                  setEverydayOpen(false);
                  setNamedId(undefined);
                },
              }
            : undefined
        }
        endSlot={
          named ? (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <IconButton size="sm" label={`More for ${named.name}`}>
                  <DesktopIcon name="Ellipsis" />
                </IconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem
                  variant="destructive"
                  onSelect={() => setDeleting(true)}
                >
                  <DesktopIcon name="Trash2" />
                  Delete workflow…
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          ) : directory ? (
            <>
              {!workflows.some(
                ({ id, project_id }) =>
                  id !== EVERYDAY_WORKFLOW_ID && project_id === null,
              ) && (
                <p className="wf-workspace-reach" aria-live="polite">
                  {sharing.length
                    ? `Used by ${new Intl.ListFormat().format([...sharing.map(({ name, archived }) => (archived ? `${name} (archived)` : name)), "tickets without a Project"])}.`
                    : "Only tickets without a Project use these statuses."}
                </p>
              )}
              <Button
                variant="outline"
                size="sm"
                onClick={() => setCreating(true)}
              >
                <DesktopIcon name="Plus" size={14} />
                <span className="max-sm:sr-only">New workflow</span>
              </Button>
            </>
          ) : (
            everyday && (
              <p className="wf-workspace-reach" aria-live="polite">
                {sharing.length
                  ? `Used by ${new Intl.ListFormat().format([...sharing.map(({ name, archived }) => (archived ? `${name} (archived)` : name)), "tickets without a Project"])}.`
                  : "Only tickets without a Project use these statuses."}
              </p>
            )
          )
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
            types={setup?.ticket_types ?? []}
            counts={counts?.steps}
            onOpenWorkflow={(id) => {
              returnScroll.current =
                shell.current?.closest<HTMLElement>(".settings-page")
                  ?.scrollTop ?? 0;
              opening.current = true;
              setNamedId(id);
            }}
            onOpen={() => {
              returnScroll.current =
                shell.current?.closest<HTMLElement>(".settings-page")
                  ?.scrollTop ?? 0;
              opening.current = true;
              setEverydayOpen(true);
            }}
          />
        ) : named ? (
          <NamedWorkflowEditor
            key={named.id}
            workflow={named}
            projects={projects}
            types={setup?.ticket_types ?? []}
            counts={counts?.steps}
            view={view}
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
      {creating && (
        <NewWorkflowDialog
          open={!operation.review}
          workflows={workflows.filter(({ project_id }) => project_id === null)}
          failure={operation.failure}
          busy={operation.busy}
          onClose={() => setCreating(false)}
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
                setCreating(false);
                if (created) {
                  opening.current = true;
                  setNamedId(created.id);
                }
              },
            })
          }
        />
      )}
      {deleting && named && (
        <DeleteWorkflowDialog
          open={!operation.review}
          workflow={named}
          workflows={workflows}
          types={setup?.ticket_types ?? []}
          busy={operation.busy}
          failure={operation.failure}
          onClose={() => setDeleting(false)}
          onDelete={(replacement) =>
            void operation.apply({
              request: {
                changes: [
                  {
                    kind: "delete_workflow",
                    id: named.id,
                    types_follow: replacement,
                  },
                ],
              },
              title: `Delete ${named.name}?`,
              label: "Delete workflow",
              message: `Deleted ${named.name}`,
              destructive: true,
              onApplied: () => {
                setDeleting(false);
                setNamedId(undefined);
                returningId.current = undefined;
                returning.current = true;
              },
            })
          }
        />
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
