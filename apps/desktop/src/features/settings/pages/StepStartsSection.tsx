/** The same starts as the Automations page, under one heading, closed at first. */
import { Disclosure } from "@/components/ui/disclosure";
import { Switch } from "@/components/ui/switch";
import { agentsRead } from "@/features/agents/reads-boot";
import type { Agent } from "@/features/agents/client";
import { useStepName } from "@/features/automations/step-names";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import {
  accessLabel,
  useStepAutomations,
} from "@/features/workflow/step-starts";
import { useStepSwitch } from "@/features/workflow/use-step-switch";
import { useRead } from "@/lib/workspace-reads";

export function StepStartsSection() {
  const steps = useStepAutomations().value ?? [];
  const agents: Agent[] = useRead(agentsRead, null).value ?? [];
  const switching = useStepSwitch();
  const name = useStepName();
  if (!steps.length) return null;
  return (
    <section className="settings-section step-starts">
      <Disclosure variant="gutter" label="From workflows" count={steps.length}>
        <SettingsList>
          {steps.map((step) => (
            <SettingsRow
              key={step.step_id}
              title={name(step)}
              titleId={`step-start-${step.step_id}`}
              description={`${agents.find(({ id }) => id === step.agent)?.name ?? "Agent unavailable"} · ${accessLabel(step.access)}`}
              trailing={
                <Switch
                  aria-labelledby={`step-start-${step.step_id}`}
                  checked={step.on}
                  disabled={switching.busy}
                  onCheckedChange={(on) => switching.set([step], on)}
                />
              }
            />
          ))}
        </SettingsList>
      </Disclosure>
      {switching.question}
    </section>
  );
}
