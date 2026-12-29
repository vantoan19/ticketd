import { useState } from "react";
import { Button } from "@/components/ui/button";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { sectionMeta } from "@/features/settings/settings-sections";
import type { Project } from "@/lib/api/client";
import { projectStatusesClient } from "@/lib/api/project-statuses";
import { read, useRead } from "@/lib/workspace-reads";
import { FieldsStudio } from "./FieldsStudio";
import { StatusFlow } from "./StatusFlow";
import { ColorIcon } from "./StepPanels";
import { WorkflowScopePicker } from "./WorkflowScopePicker";
import type { WorkflowTab } from "./navigation";
import "./workflow.css";

const workspaceStatusesRead = read({
  key: "workspace-statuses",
  call: () => projectStatusesClient.workspaceStatuses(),
  failure: "load the Workspace statuses",
});

function WorkspaceStatuses() {
  const statuses = useRead(workspaceStatusesRead, null);
  if (statuses.failure)
    return (
      <p className="wf-scope-note" role="alert">
        {statuses.failure.title}.{" "}
        <Button variant="ghost" size="sm" onClick={() => void statuses.retry()}>
          Retry
        </Button>
      </p>
    );
  if (!statuses.value)
    return (
      <p role="status" className="wf-scope-note">
        Loading Workspace statuses…
      </p>
    );
  const { own, statuses: steps } = statuses.value;
  return (
    <>
      <p className="wf-scope-note">
        {own
          ? "Tickets without a Project use these Workspace statuses."
          : "The Workspace uses the built-in statuses."}
      </p>
      <ol aria-label="Workspace statuses" className="wf-workspace-statuses">
        {steps.map((step) => (
          <li className="wf-card" key={step.id ?? step.kind}>
            <span className="wf-card-kind">
              <ColorIcon item={step} />
              <span className="wf-count" aria-label={`${step.tickets} tickets`}>
                {step.tickets}
              </span>
            </span>
            <span className="wf-card-name">{step.name}</span>
          </li>
        ))}
      </ol>
    </>
  );
}

export function SettingsWorkflow({
  projects,
  initialTab = "statuses",
  initialField,
}: {
  projects: Project[];
  initialTab?: WorkflowTab | undefined;
  initialField?: string | undefined;
}) {
  const [tab, setTab] = useState<WorkflowTab>(initialTab);
  const [projectId, setProjectId] = useState<string>();
  const [workspaceField, setWorkspaceField] = useState(initialField);
  const active = projects.filter(({ archived }) => !archived);
  const project = active.find(({ id }) => id === projectId);
  return (
    <div className="wf-settings">
      <SettingsPage
        {...sectionMeta("workflow")}
        group="Settings"
        compactHeader
        titleAccessory={
          <WorkflowScopePicker
            projects={active}
            project={project}
            onSelect={(id) => {
              setWorkspaceField(undefined);
              setProjectId(id);
            }}
          />
        }
        headerAction={
          <SegmentedControl
            aria-label="Workflow section"
            value={tab}
            onValueChange={setTab}
            options={[
              { value: "statuses", label: "Statuses" },
              { value: "fields", label: "Fields" },
            ]}
          />
        }
      >
        {tab === "statuses" ? (
          project ? (
            <StatusFlow
              key={project.id}
              project={project}
              showOwnership
              onWorkspaceStatuses={() => setProjectId(undefined)}
            />
          ) : (
            <WorkspaceStatuses />
          )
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
