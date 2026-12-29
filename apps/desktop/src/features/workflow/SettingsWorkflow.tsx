import { useState } from "react";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { sectionMeta } from "@/features/settings/settings-sections";
import type { Project } from "@/lib/api/client";
import { FieldsStudio } from "./FieldsStudio";
import { StatusFlow } from "./StatusFlow";
import { WorkflowScopePicker } from "./WorkflowScopePicker";
import type { WorkflowTab } from "./navigation";
import "./workflow.css";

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
  const sharing = projects.filter(
    ({ status_source }) => status_source === "workspace",
  );
  return (
    <div className="wf-settings">
      <SettingsPage
        {...sectionMeta("workflow")}
        group="Settings"
        compactHeader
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
          <div className="auto-editor wf-settings-status-flow">
            <StatusFlow
              key={project?.id ?? "workspace"}
              {...(project ? { project } : { projects })}
              showOwnership
              onWorkspaceStatuses={() => setProjectId(undefined)}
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
