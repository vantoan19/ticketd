import { sectionMeta } from "@/features/settings/settings-sections";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { useWorkspaceInstructions } from "@/features/instructions/api";
import { TopicInstructionsSection } from "@/features/instructions/TopicInstructionsSection";
import { WorkflowGuideSection } from "@/features/instructions/WorkflowGuideSection";

export function InstructionsPage() {
  const instructions = useWorkspaceInstructions();
  return (
    <SettingsPage {...sectionMeta("instructions")}>
      <WorkflowGuideSection instructions={instructions} />
      <TopicInstructionsSection instructions={instructions} />
    </SettingsPage>
  );
}
