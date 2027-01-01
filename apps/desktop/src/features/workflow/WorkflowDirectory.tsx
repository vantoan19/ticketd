import { Fragment, type Ref } from "react";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { plural } from "@/lib/format";
import { useRead } from "@/lib/workspace-reads/use-read";
import { ColorIcon } from "./StepPanels";
import { statusesRead, visibleSteps } from "./steps";

export const EVERYDAY = "Everyday";

export function WorkflowDirectory({
  opener,
  onOpen,
}: {
  opener: Ref<HTMLButtonElement>;
  onOpen: (opener: HTMLButtonElement | null) => void;
}) {
  const { value, failure, retry } = useRead(statusesRead, null);
  return (
    <div className="wf-directory">
      <p className="wf-directory-note">
        The numbers show how many tickets are at each step.
      </p>
      {failure && (
        <p role="alert">
          {failure.title}.{" "}
          <Button variant="ghost" size="sm" onClick={() => void retry()}>
            Retry
          </Button>
        </p>
      )}
      {value ? (
        <SettingsList role="list" aria-label="Workflows">
          <WorkflowRow
            name={EVERYDAY}
            description="Tickets without a type"
            steps={visibleSteps(value)}
            opener={opener}
            onOpen={onOpen}
          />
        </SettingsList>
      ) : (
        !failure && <p role="status">Loading workflows…</p>
      )}
    </div>
  );
}

function WorkflowRow({
  name,
  description,
  steps,
  opener,
  onOpen,
}: {
  name: string;
  description: string;
  steps: ReturnType<typeof visibleSteps>;
  opener: Ref<HTMLButtonElement>;
  onOpen: (opener: HTMLButtonElement | null) => void;
}) {
  const tickets = steps.reduce((total, step) => total + step.tickets, 0);
  return (
    <SettingsRow
      className="wf-directory-row"
      role="listitem"
      title={name}
      description={description}
      detail={
        <div className="wf-directory-summary">
          <ol className="wf-step-strip" aria-label={`Steps of ${name}`}>
            {steps.map((step, index) => (
              <Fragment key={step.id ?? step.kind}>
                {index > 0 && (
                  <li className="wf-step-strip-line" aria-hidden="true" />
                )}
                <li className="wf-step-strip-cell">
                  <Tooltip content={step.name}>
                    <span>
                      <ColorIcon item={step} />
                    </span>
                  </Tooltip>
                  <span className="sr-only">
                    {step.name}, {plural(step.tickets, "ticket")}
                  </span>
                  <span aria-hidden="true">{step.tickets || "·"}</span>
                </li>
              </Fragment>
            ))}
          </ol>
          <span className="wf-directory-total">
            {plural(tickets, "ticket")}
          </span>
        </div>
      }
      onOpen={onOpen}
      openButtonRef={opener}
      openLabel={`Open ${name}`}
    />
  );
}
