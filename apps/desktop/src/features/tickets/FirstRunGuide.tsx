import { useContext, useEffect, useState, type ReactNode } from "react";
import { enter } from "@/components/ui/enter";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DrawnPath } from "@/components/ui/motion";
import { Button } from "@/components/ui/button";
import { PaneHeader } from "@/components/ui/list-header";
import { Tooltip } from "@/components/ui/tooltip";
import { Kbd } from "@/components/ui/kbd";
import { emptyCopy } from "@/lib/empty-copy-views";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { useSyncStatus } from "@/features/sync/sync-status";
import { useSettingsState } from "@/features/settings/use-settings-state";
import { setupStep } from "@/features/setup/setup-state";
import { firstRunTicket } from "./first-run-ticket";
import "./first-run.css";

/**
 * A guide to existing actions, with completion read from their real state.
 * It arrives in a short cascade (header, heading, the steps card, hint) of its own (enter.ts). Once the list holds the first ticket
 * the guide is simply no longer rendered: it is a page of the shell, whose
 * picture of it fades out (ViewRegion) and which the list then replaces.
 */
export function FirstRunGuide({
  onCreate,
  disabledReason,
}: {
  onCreate: (trigger: HTMLButtonElement) => void;
  disabledReason: string | null;
}) {
  const settings = useContext(SettingsNavigation);
  const { status } = useSyncStatus();
  // The same state as Set up ticketd, so "Let your agents in" ticks only when
  // the command and every agent's skill are in place. Unread until it is back:
  // a step already done then shows its check instead of drawing it (Step's `settled`).
  const { setup, refreshIndicators } = useSettingsState();
  useEffect(() => refreshIndicators("command-line"), [refreshIndicators]);
  useEffect(() => refreshIndicators("agent-skills"), [refreshIndicators]);
  const agents = setup ? setupStep(setup, "agents") : null;
  const agentsReady = agents?.done ?? false;
  const connected = status?.connection === "connected";
  const copy = emptyCopy("workspace-first-run");
  return (
    <div className="first-run-host mgmt-first-run" data-own-entrance="">
      <div {...enter(0)}>
        <PaneHeader title="All tickets" />
      </div>
      <div
        className="mgmt-welcome-scroll q-scroll"
        role="region"
        aria-labelledby="first-run-title"
      >
        <section className="mgmt-welcome">
          <div {...enter(1)}>
            <img
              className="mgmt-welcome-ticket"
              src={firstRunTicket}
              alt=""
              draggable={false}
            />
            <h2 id="first-run-title">{copy.title}</h2>
            <p>
              {connected
                ? "Your tickets sync across your computers."
                : copy.sentence}
            </p>
          </div>
          <ol className="mgmt-welcome-steps" data-slot="steps" {...enter(2)}>
            <GuideStep
              number={1}
              current
              title="Create your first ticket"
              description="All you need is a title."
              action={
                <Tooltip
                  content={disabledReason ?? "New ticket"}
                  shortcut={shortcutLabel("new-ticket")}
                >
                  <Button
                    size="compact"
                    aria-disabled={!!disabledReason}
                    aria-description={disabledReason ?? undefined}
                    aria-keyshortcuts={ariaKeyShortcuts("new-ticket")}
                    onClick={(event) => {
                      if (!disabledReason) onCreate(event.currentTarget);
                    }}
                  >
                    New ticket{" "}
                    <Kbd tone="inverted">{shortcutLabel("new-ticket")}</Kbd>
                  </Button>
                </Tooltip>
              }
            />
            <GuideStep
              number={2}
              done={agentsReady}
              settled={agents?.settled ?? false}
              title="Work with your agents"
              note={agentsReady ? "Ready" : undefined}
              description={
                agentsReady
                  ? "Claude Code and Codex can read and update tickets."
                  : "Let Claude Code and Codex read and update tickets."
              }
              action={
                <Tooltip content="Open Set up ticketd">
                  <Button
                    size="compact"
                    variant="outline"
                    onClick={() => settings?.("setup")}
                  >
                    Set up ticketd
                  </Button>
                </Tooltip>
              }
            />
            <GuideStep
              number={3}
              done={connected}
              settled={status !== null}
              title="Sync across computers"
              note={connected ? "Connected" : "Optional"}
              description="Use this workspace on another computer."
              action={
                <Tooltip
                  content="Open Workspace sync"
                  shortcut={shortcutLabel("go-sync")}
                >
                  <Button
                    size="compact"
                    variant="outline"
                    aria-keyshortcuts={ariaKeyShortcuts("go-sync")}
                    onClick={() => settings?.("workspace-sync")}
                  >
                    Workspace sync
                  </Button>
                </Tooltip>
              }
            />
          </ol>
          <p className="mgmt-welcome-hint" {...enter(3)}>
            Press <Kbd>{shortcutLabel("command-palette")}</Kbd> to search or
            jump anywhere.
          </p>
        </section>
      </div>
    </div>
  );
}

/**
 * One row of the checklist. A step that completes while it is on screen draws
 * its check; one already done when its state first settled just shows it.
 */
function GuideStep({
  number,
  current = false,
  done = false,
  settled = true,
  title,
  note,
  description,
  action,
}: {
  number: number;
  current?: boolean;
  done?: boolean;
  settled?: boolean;
  title: string;
  note?: string | undefined;
  description: string;
  action: ReactNode;
}) {
  const [arrivedDone, setArrivedDone] = useState<boolean | null>(null);
  if (settled && arrivedDone === null) setArrivedDone(done);
  return (
    <li
      data-slot="step"
      data-state={done ? "done" : current ? "current" : undefined}
      aria-current={current ? "step" : undefined}
    >
      <span
        className="mgmt-step-number"
        data-slot="step-number"
        aria-hidden="true"
      >
        {!done ? (
          number
        ) : arrivedDone === false ? (
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth={2}
            strokeLinecap="round"
            strokeLinejoin="round"
          >
            <DrawnPath d="M20 6 9 17l-5-5" />
          </svg>
        ) : (
          <DesktopIcon name="Check" size={14} />
        )}
      </span>
      <span>
        {done && <span className="sr-only">Completed: </span>}
        <strong>{title}</strong>
        {note && <span className="mgmt-step-note"> · {note}</span>}
        <small>{description}</small>
      </span>
      {action}
    </li>
  );
}
