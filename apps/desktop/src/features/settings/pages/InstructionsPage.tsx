import { useState } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { sectionMeta } from "@/features/settings/settings-sections";
import { SettingsDrillIn } from "@/features/settings/layout/SettingsDrillIn";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  useProjectInstructionsSummaries,
  useWorkspaceInstructions,
} from "@/features/instructions/api";
import { ProjectInstructionsEditor } from "@/features/instructions/ProjectInstructionsEditor";
import { projectInstructionOverrides } from "@/features/instructions/project-summary";
import { TopicInstructionsSection } from "@/features/instructions/TopicInstructionsSection";
import { WorkflowGuideSection } from "@/features/instructions/WorkflowGuideSection";
import { ProjectIcon } from "@/features/projects/ProjectIcon";

export function InstructionsPage({
  initialProjectId,
}: {
  initialProjectId?: string | undefined;
}) {
  const instructions = useWorkspaceInstructions();
  const projects = useProjectInstructionsSummaries(true);
  const activeProjects = projects.value?.filter(({ archived }) => !archived);
  const [selected, setSelected] = useState(initialProjectId);
  const project = projects.value?.find(
    ({ project_id }) => project_id === selected,
  );
  if (project) {
    return (
      <SettingsDrillIn
        parent="instructions"
        label={project.project_name}
        icon={sectionMeta("instructions").icon}
        iconContent={
          <ProjectIcon
            project={{ id: project.project_id, title: project.project_name }}
            size={20}
          />
        }
        lede={`Instructions for ${project.project_name}. Unchanged topics follow Workspace defaults.`}
        onBack={() => setSelected(undefined)}
      >
        <ProjectInstructionsEditor
          projectId={project.project_id}
          archived={project.archived}
        />
      </SettingsDrillIn>
    );
  }

  return (
    <SettingsPage {...sectionMeta("instructions")}>
      <WorkflowGuideSection instructions={instructions} />
      <TopicInstructionsSection instructions={instructions} />
      <SettingsSection
        title="By Project"
        caption="Tailor the Workflow guide or specific topics for one Project. Archived Projects stay read-only on the Projects page."
      >
        {projects.failure && (
          <FailureAlert
            size="compact"
            failure={projects.failure}
            onRetry={() => void projects.retry()}
          />
        )}
        {projects.status === "loading" && (
          <SettingsList aria-busy="true" aria-label="By Project">
            <SettingsRow title={<Skeleton className="h-4 w-36" />} />
          </SettingsList>
        )}
        {activeProjects && (
          <SettingsList>
            {activeProjects.length === 0 && (
              <SettingsRow description="No active Projects." />
            )}
            {activeProjects.map(
              ({ project_id: id, project_name: name, ...summary }) => (
                <SettingsRow
                  key={id}
                  leading={
                    <ProjectIcon project={{ id, title: name }} size={20} />
                  }
                  title={name}
                  description={
                    projectInstructionOverrides({
                      project_id: id,
                      project_name: name,
                      ...summary,
                    }) || "Using Workspace defaults"
                  }
                  onOpen={() => setSelected(id)}
                  openLabel={`Open instructions for ${name}`}
                />
              ),
            )}
          </SettingsList>
        )}
      </SettingsSection>
    </SettingsPage>
  );
}
