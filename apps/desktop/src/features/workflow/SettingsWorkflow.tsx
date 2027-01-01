import { useLayoutEffect, useRef, useState } from "react";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { sectionMeta } from "@/features/settings/settings-sections";
import type { Project } from "@/lib/api/client";
import { FieldsStudio } from "./FieldsStudio";
import { StatusFlow, type WorkflowView } from "./StatusFlow";
import { EVERYDAY, WorkflowDirectory } from "./WorkflowDirectory";
import { WorkflowScopePicker } from "./WorkflowScopePicker";
import type { StatusFlowIntent, WorkflowTab } from "./navigation";
import "./workflow.css";

export function SettingsWorkflow({
  projects,
  initialTab = "statuses",
  initialField,
  initialStatusEdit,
  onInitialStatusEditConsumed,
}: {
  projects: Project[];
  initialTab?: WorkflowTab | undefined;
  initialField?: string | undefined;
  initialStatusEdit?: StatusFlowIntent | undefined;
  onInitialStatusEditConsumed?: (() => void) | undefined;
}) {
  const [tab, setTab] = useState<WorkflowTab>(initialTab);
  const [projectId, setProjectId] = useState<string>();
  const [everydayOpen, setEverydayOpen] = useState(
    initialStatusEdit !== undefined,
  );
  const shell = useRef<HTMLDivElement>(null);
  const returnScroll = useRef(0);
  const everydayOpener = useRef<HTMLButtonElement>(null);
  const [view, setView] = useState<WorkflowView>("board");
  const returning = useRef(false);
  const opening = useRef(false);
  const [workspaceField, setWorkspaceField] = useState(initialField);
  const [workspaceStatusEdit, setWorkspaceStatusEdit] =
    useState(initialStatusEdit);
  const active = projects.filter(({ archived }) => !archived);
  const project = active.find(({ id }) => id === projectId);
  const everyday = tab === "statuses" && !project && everydayOpen;
  const directory = tab === "statuses" && !project && !everydayOpen;
  useLayoutEffect(() => {
    const root = shell.current;
    const scroller = root?.closest<HTMLElement>(".settings-page");
    if (everyday && opening.current) {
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
  }, [directory, everyday]);
  const sharing = projects.filter(
    ({ status_source }) => status_source === "workspace",
  );
  return (
    <div className="wf-settings" ref={shell}>
      <SettingsPage
        {...sectionMeta("workflow")}
        group="Settings"
        compactHeader
        title={everyday ? EVERYDAY : undefined}
        drillIn={
          everyday
            ? {
                parent: "Workflow",
                onBack: () => {
                  returning.current = true;
                  setEverydayOpen(false);
                },
              }
            : undefined
        }
        endSlot={
          tab === "statuses" &&
          !project && (
            <p className="wf-workspace-reach" aria-live="polite">
              {sharing.length
                ? `Used by ${new Intl.ListFormat().format([...sharing.map(({ name, archived }) => (archived ? `${name} (archived)` : name)), "tickets without a Project"])}.`
                : "Only tickets without a Project use these statuses."}
            </p>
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
              setProjectId(id);
            }}
          />
        }
        headerAction={
          everyday ? (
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
            onOpen={() => {
              returnScroll.current =
                shell.current?.closest<HTMLElement>(".settings-page")
                  ?.scrollTop ?? 0;
              opening.current = true;
              setEverydayOpen(true);
            }}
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
    </div>
  );
}
