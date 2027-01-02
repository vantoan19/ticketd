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
        <>
          <p>{project}’s tickets keep their steps.</p>
          <p>
            Later changes to the Workspace’s {workflow} won’t reach {project}.
            You can go back to the Workspace’s {workflow} at any time.
          </p>
        </>
      ) : (
        <RadioGroup.Root
          aria-label="Who should this change apply to?"
          orientation="vertical"
          className="grid rounded-lg border"
          value={choice}
          onValueChange={setChoice}
        >
          {[
            {
              id: "project",
              label: `Only ${project}`,
              description: `${project} gets its own copy to change. Later Workspace changes won’t reach it.`,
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
              className="flex items-center gap-4 rounded-sm px-4 py-3 text-start focus-visible:outline-2"
            >
              <span
                aria-hidden="true"
                className="flex size-4 shrink-0 items-center justify-center rounded-full border border-muted-foreground"
              >
                <RadioGroup.Indicator className="flex size-4 items-center justify-center rounded-full bg-foreground">
                  <span className="size-1 rounded-full bg-background" />
                </RadioGroup.Indicator>
              </span>
              <span className="grid gap-1">
                <span className="font-medium">{label}</span>
                <span className="text-muted-foreground">{description}</span>
              </span>
            </RadioGroup.Item>
          ))}
        </RadioGroup.Root>
      )}
      <p>No Agent starts because of this change.</p>
    </DialogShell>
  );
}
