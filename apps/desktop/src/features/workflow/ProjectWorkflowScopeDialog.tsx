import { useState } from "react";
import { RadioGroup } from "radix-ui";
import { DialogShell } from "@/components/ui/dialog-shell";

export function ProjectWorkflowScopeDialog({
  project,
  workflow,
  copying,
  reach,
  onClose,
  onEveryone,
  onProject,
}: {
  project: string;
  workflow: string;
  copying: boolean;
  reach: string;
  onClose: () => void;
  onEveryone: () => void;
  onProject: () => void;
}) {
  const [choice, setChoice] = useState("project");
  const copyLabel = `Give ${project} its own copy`;
  return (
    <DialogShell
      open
      size="sm"
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={copying ? `${copyLabel}?` : "Who should this change apply to?"}
      description={`${project} uses the Workspace’s ${workflow}.`}
      primaryLabel={choice === "project" ? copyLabel : "Change for everyone"}
      blockedReason={null}
      onSubmit={choice === "project" ? onProject : onEveryone}
    >
      {copying ? (
        <p>
          {project}’s tickets keep their steps. Changes to the Workspace’s{" "}
          {workflow} stay in the Workspace workflow.
        </p>
      ) : (
        <RadioGroup.Root
          aria-label="Who should this change apply to?"
          className="grid gap-2"
          value={choice}
          onValueChange={setChoice}
        >
          {[
            {
              id: "project",
              label: `Only ${project}`,
              description: `${project} gets its own copy to change. Its tickets keep their steps.`,
            },
            {
              id: "everyone",
              label: "Everyone who uses it",
              description: reach,
            },
          ].map(({ id, label, description }) => (
            <RadioGroup.Item
              key={id}
              value={id}
              className="grid gap-1 rounded-md border px-3 py-2 text-start focus-visible:outline-2 data-[state=checked]:border-ring"
            >
              <span>{label}</span>
              <span className="text-muted-foreground">{description}</span>
            </RadioGroup.Item>
          ))}
        </RadioGroup.Root>
      )}
    </DialogShell>
  );
}
