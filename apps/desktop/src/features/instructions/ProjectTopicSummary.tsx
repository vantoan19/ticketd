import { SegmentedControl } from "@/components/ui/segmented-control";
import type {
  InstructionMode,
  InstructionTopic,
} from "@/features/documents/api";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import { instructionModes } from "./mode-copy";
import { topicCopy } from "./topic-copy";

export function ProjectTopicSummary({
  projectId,
  name,
  topic,
  mode,
  disabled,
  onChange,
}: {
  projectId: string;
  name: string;
  topic: InstructionTopic;
  mode: InstructionMode;
  disabled: boolean;
  onChange: (mode: InstructionMode) => void;
}) {
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <span className="document-meta-part">
          <ProjectIcon project={{ id: projectId, title: name }} size={16} />
          {name}
        </span>
        <SegmentedControl
          className="max-w-full"
          aria-label="How these instructions apply"
          value={mode}
          onValueChange={onChange}
          options={instructionModes.map(({ value, label }) => ({
            value,
            label,
            disabled,
          }))}
        />
      </div>
      <span>
        Agents read these right before {topicCopy[topic].before} in {name}.
      </span>
    </div>
  );
}
