import { useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import { ChoiceTile, ChoiceTiles } from "@/components/ui/choice-tiles";
import { ColorIcon } from "./StepPanels";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { Workflow } from "@/lib/api/workflow-contract";

export function NewWorkflowDialog({
  open,
  workflows,
  initialSource,
  resolveReturnFocus,
  failure,
  busy,
  onClose,
  onCreate,
}: {
  open: boolean;
  workflows: readonly Workflow[];
  initialSource?: string | undefined;
  resolveReturnFocus?: (() => HTMLElement | null) | undefined;
  failure: FailureDescription | null;
  busy: boolean;
  onClose: () => void;
  onCreate: (name: string, from: string | null) => void;
}) {
  const [name, setName] = useState("");
  const [source, setSource] = useState(initialSource ?? "empty");
  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title="New workflow"
      {...(resolveReturnFocus && { resolveReturnFocus })}
      primaryLabel="Create workflow"
      blockedReason={name.trim() ? null : "Enter a workflow name."}
      onSubmit={() => onCreate(name.trim(), source === "empty" ? null : source)}
      error={failure && <FailureAlert failure={failure} />}
      busy={busy}
      preventDismiss={busy}
    >
      <div className="grid gap-4">
        <label className="grid gap-1.5">
          <span>Name</span>
          <Input
            value={name}
            placeholder="Release, Support, Content…"
            maxLength={80}
            onChange={(event) => setName(event.target.value)}
          />
        </label>
        <div className="grid gap-1.5">
          <span>Start from one of these.</span>
          <ChoiceTiles
            variant="rows"
            aria-label="Start from"
            value={source}
            onValueChange={setSource}
            disabled={busy}
          >
            <ChoiceTile
              value="empty"
              title="Empty workflow"
              description="Add the steps you need."
            />
            {workflows.map(({ id, name, about, steps }) => (
              <ChoiceTile key={id} value={id} title={name} description={about}>
                {steps.length > 0 && (
                  <span
                    className="mt-1 flex flex-wrap gap-1.5"
                    aria-hidden="true"
                  >
                    {steps.map((step) => (
                      <ColorIcon key={step.id} item={step} />
                    ))}
                  </span>
                )}
              </ChoiceTile>
            ))}
          </ChoiceTiles>
        </div>
      </div>
    </DialogShell>
  );
}
