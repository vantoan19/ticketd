/** Who gets which access, asked once before a step is switched on. */
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { accessLabel, type Access } from "./step-starts";

export type Raise = {
  step: string;
  agent: string;
  access: Access;
  /** What the commands of its app can touch. */
  reach: string | null;
};

export function SwitchOnQuestion({
  raises,
  busy,
  failure,
  onCancel,
  onAllow,
}: {
  raises: readonly Raise[] | null;
  busy: boolean;
  failure?: FailureDescription | null | undefined;
  onCancel: () => void;
  onAllow: () => void;
}) {
  if (!raises) return null;
  const reaches = [...new Set(raises.flatMap(({ reach }) => reach ?? []))];
  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onCancel();
      }}
      size="sm"
      title={raises.length === 1 ? "Switch it on?" : "Switch them on?"}
      description="Each Agent gets the access its work needs, on this computer."
      primaryLabel="Allow and switch on"
      blockedReason={null}
      busy={busy}
      preventDismiss={busy}
      onSubmit={onAllow}
      error={failure && <FailureAlert failure={failure} />}
    >
      <ul className="grid gap-2">
        {raises.map(({ step, agent, access }) => (
          <li key={step}>
            <span>
              {agent} at {step}
            </span>
            <span className="block text-muted-foreground">
              {accessLabel(access)}
            </span>
          </li>
        ))}
      </ul>
      {reaches.length > 0 && (
        <p className="mt-3 text-muted-foreground">{reaches.join(" ")}</p>
      )}
    </DialogShell>
  );
}
