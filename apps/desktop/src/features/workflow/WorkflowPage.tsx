/** A Project's workflow, shaped directly: its statuses as steps on a line, and its tickets under them. */
import { useEffect, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { SegmentedControl } from "@/components/ui/segmented-control";
import "@/features/automations/automations.css";
import type { Project } from "@/lib/api/client";
import { FieldsStudio } from "./FieldsStudio";
import { StatusFlow } from "./StatusFlow";
import "./workflow.css";

export function WorkflowPage({
  projects,
  known,
  projectId,
  onTickets,
  opened,
}: {
  /** The status to show open. */
  opened?: string | undefined;
  projects: Project[];
  /** Whether the Projects have been read, so a missing one is gone. */
  known: boolean;
  projectId: string | null;
  /** Back to the Project's tickets, or to all of them without one. */
  onTickets: (projectId?: string) => void;
}) {
  const project = projects.find(({ id }) => id === projectId);
  const gone = known && !project;
  const [tab, setTab] = useState<"statuses" | "fields">("statuses");
  useEffect(() => {
    if (gone) onTickets();
  }, [gone, onTickets]);
  if (!project) return null;
  return (
    <section
      className="ticket-detail chat-pane auto-editor wf-page"
      data-management-pane="automation"
      aria-label={`${project.name} workflow`}
    >
      <div className="detail-header">
        <div className="detail-title-group">
          <IconButton
            label={`Back to ${project.name}`}
            onClick={() => onTickets(project.id)}
          >
            <DesktopIcon name="ArrowLeft" />
          </IconButton>
          <h2 className="chat-head-title" tabIndex={-1}>
            <span className="wf-crumb">{project.name} / </span>Workflow
          </h2>
          <SegmentedControl
            aria-label="Show"
            value={tab}
            onValueChange={setTab}
            options={[
              { value: "statuses", label: "Statuses" },
              { value: "fields", label: "Fields" },
            ]}
          />
        </div>
      </div>
      {tab === "statuses" ? (
        <StatusFlow
          key={project.id}
          project={project}
          projects={projects}
          opened={opened}
        />
      ) : (
        <FieldsStudio key={project.id} project={project} projects={projects} />
      )}
    </section>
  );
}
