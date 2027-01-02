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
import { reportSwitchesRead } from "@/features/plans/review/reads";
import {
  accessLabel,
  useStepAutomations,
} from "@/features/workflow/step-starts";
import { useStepSwitch } from "@/features/workflow/use-step-switch";
import { planReviewsClient } from "@/lib/api/plan-reviews";
import { describeFailure } from "@/lib/api/describe-failure";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { useState } from "react";
import { FailureAlert } from "@/components/ui/failure-alert";

export function StepStartsSection() {
  const steps = useStepAutomations().value ?? [];
  const agents: Agent[] = useRead(agentsRead, null).value ?? [];
  const switching = useStepSwitch();
  const name = useStepName();
  // A Plan reviewed once starts its report the way a step starts its Agent.
  const reports = useRead(reportSwitchesRead, null).value ?? [];
  const wrote = useWrote();
  const [failure, setFailure] = useState<ReturnType<
    typeof describeFailure
  > | null>(null);
  const [busy, setBusy] = useState(false);
  const count = steps.length + reports.length;
  if (!count) return null;

  async function switchReport(planId: string, on: boolean) {
    setBusy(true);
    setFailure(null);
    try {
      await planReviewsClient.switch(planId, on);
      await wrote();
    } catch (reason) {
      setFailure(describeFailure(reason, "switch the report"));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="settings-section step-starts">
      <Disclosure variant="gutter" label="From workflows" count={count}>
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
          {reports.map((report) => (
            <SettingsRow
              key={report.plan_id}
              title={`Report: ${report.plan}`}
              titleId={`report-start-${report.plan_id}`}
              description={`${report.agent} · Read and run checks`}
              trailing={
                <Switch
                  aria-labelledby={`report-start-${report.plan_id}`}
                  checked={report.on}
                  disabled={busy}
                  onCheckedChange={(on) =>
                    void switchReport(report.plan_id, on)
                  }
                />
              }
            />
          ))}
        </SettingsList>
        {failure && <FailureAlert failure={failure} size="compact" />}
      </Disclosure>
      {switching.question}
    </section>
  );
}
