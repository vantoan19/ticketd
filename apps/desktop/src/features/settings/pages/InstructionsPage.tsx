import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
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
  const projectSection = useRef<HTMLElement>(null);
  const openers = useRef(new Map<string, HTMLButtonElement>());
  const returnProject = useRef<string | null>(null);
  const project = projects.value?.find(
    ({ project_id }) => project_id === selected,
  );
  useEffect(() => {
    if (project || returnProject.current === null) return;
    const target =
      openers.current.get(returnProject.current) ??
      projectSection.current?.querySelector<HTMLElement>("[data-focus-target]");
    returnProject.current = null;
    target?.focus();
  }, [project]);

  if (project) {
    return (
      <SettingsDrillIn
        parent="instructions"
        scrollTitleIntoView
        label={project.project_name}
        icon={sectionMeta("instructions").icon}
        iconContent={
          <ProjectIcon
            project={{ id: project.project_id, title: project.project_name }}
            size={20}
          />
        }
        lede="Workspace instructions apply wherever this Project has no override."
        onBack={() => {
          returnProject.current = project.project_id;
          setSelected(undefined);
        }}
      >
        <ProjectInstructionsEditor
          projectId={project.project_id}
          archived={project.archived}
        />
      </SettingsDrillIn>
    );
  }

  return (
    <SettingsPage
      {...sectionMeta("instructions")}
      titleAccessory={
        <Button
          type="button"
          variant="link"
          size="sm"
          onClick={() => {
            const heading = projectSection.current?.querySelector<HTMLElement>(
              "[data-focus-target]",
            );
            heading?.scrollIntoView({ block: "center" });
            heading?.focus({ preventScroll: true });
          }}
        >
          By Project
        </Button>
      }
    >
      <WorkflowGuideSection instructions={instructions} />
      <TopicInstructionsSection instructions={instructions} />
      <SettingsSection
        ref={projectSection}
        title="By Project"
        focusTarget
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
                  onOpen={() => {
                    returnProject.current = id;
                    setSelected(id);
                  }}
                  openLabel={`Open instructions for ${name}`}
                  openButtonRef={(button) => {
                    if (button) openers.current.set(id, button);
                    else openers.current.delete(id);
                  }}
                />
              ),
            )}
          </SettingsList>
        )}
      </SettingsSection>
    </SettingsPage>
  );
}
