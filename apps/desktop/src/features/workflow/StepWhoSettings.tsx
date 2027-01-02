import { useContext, useId, useRef, useState } from "react";
import { open as chooseFolder } from "@tauri-apps/plugin-dialog";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { SegmentedControl } from "@/components/ui/segmented-control";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectSeparator,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { StatusDot } from "@/components/ui/status-dot";
import { useStatusLine } from "@/components/ui/use-status-line";
import { Textarea } from "@/components/ui/textarea";
import { AgentFace } from "@/features/agents/AgentFace";
import type { Agent } from "@/features/agents/client";
import { agentsRead } from "@/features/agents/reads";
import {
  harnessStanding,
  useHarnessStatus,
} from "@/features/automations/use-harnesses";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { client, type Project } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import type {
  OutcomeStepEntries,
  StepOwnerEntries,
} from "@/lib/api/workflow-contract";
import { AutomationNavigation } from "@/features/automations/navigation";
import { SettingsNavigation } from "@/lib/settings-navigation";
import type { TicketStatus } from "@/lib/statuses";
import { useRead, useWrote } from "@/lib/workspace-reads";
import {
  ACCESS,
  commandReach,
  raisedAccess,
  useStepAutomations,
  type Access,
  type AgentWho,
} from "./step-starts";
import { SwitchOnQuestion } from "./SwitchOnQuestion";
import { useStepSwitch } from "./use-step-switch";

/** The one place that says what happens to a command an app refuses. */
const REFUSED = "An Agent stops at a command its app refuses.";

export function StepWhoSettings({
  step,
  busy,
  project,
  save,
  draft: template,
}: {
  /**
   * Set when the step belongs to a template being built: its own Agents, and
   * nothing about this computer.
   */
  draft?: { agents: readonly Agent[]; note: string | undefined } | undefined;
  step: StepOwnerEntries &
    OutcomeStepEntries & {
      id?: string | null | undefined;
      kind?: TicketStatus;
    };
  busy: boolean;
  /** The Project whose steps are shown; none for the Workspace's. */
  project?: Project | undefined;
  save: (
    entries: StepOwnerEntries & OutcomeStepEntries,
    saved: () => void,
  ) => void;
}) {
  const saved = useRead(agentsRead, null, { active: !template }).value;
  const agents = template?.agents ?? saved ?? [];
  const catalog = useHarnessCatalog();
  const statusOf = useHarnessStatus();
  const settings = useContext(SettingsNavigation);
  const wrote = useWrote();
  const { show } = useStatusLine();
  const heading = useId();
  const accessHeading = useId();
  const picker = useRef<HTMLButtonElement>(null);
  const returnToPicker = useRef(false);
  const startHeading = useId();
  const openAutomation = useContext(AutomationNavigation);
  const switching = useStepSwitch();
  const [asking, setAsking] = useState<Access>();
  const [draft, setDraft] = useState<string>();
  const owner = step.who;
  const agentId = owner?.kind === "agent" ? owner.agent : undefined;
  const chosen = agents.find(({ id }) => id === agentId);
  const says = draft ?? step.says ?? "";
  const label = agentId ? `agent:${agentId}` : (owner?.kind ?? "you");
  const appOf = (agent: Agent) =>
    catalog.find(({ id }) => id === agent.runs_with.harness);
  const app = chosen && appOf(chosen);
  const appName = app?.name ?? chosen?.runs_with.harness;
  const notSetUp =
    !template &&
    chosen &&
    !harnessStanding(statusOf(chosen.runs_with.harness)).usable;
  const noFolder = chosen && project && !project.path;
  const automations = useStepAutomations(
    !template && owner?.kind === "agent",
  ).value;
  const automatic = owner?.kind === "agent" && owner.starts === "by_itself";
  const here = automations?.find(({ step_id }) => step_id === step.id);
  // Chosen, but not switched on for this computer with this Agent and access.
  const offHere = automatic && here !== undefined && !here.on;
  const driveOnly = app?.unattended === null;
  const name = chosen?.name ?? "The Agent";

  function chooseStart(starts: AgentWho["starts"]) {
    if (owner?.kind !== "agent") return;
    // A template switches nothing on, so there is nothing to ask about.
    const raise = template ? undefined : raisedAccess(owner);
    if (starts === "by_itself" && raise) return setAsking(raise);
    save({ who: { ...owner, starts } }, () => {});
  }

  function changeOwner(value: string) {
    if (value === label && owner) return;
    if (!value.startsWith("agent:")) {
      const kind = value === "holder" || value === "nobody" ? value : "you";
      save({ who: { kind } }, () => {});
      return;
    }
    const who: AgentWho = {
      kind: "agent",
      agent: value.slice("agent:".length),
      starts: "by_hand",
      access: "read",
    };
    // A new Agent can always say that it needs something from the person.
    const outcomes = step.outcomes ?? [];
    const asks =
      step.kind === "Done" ||
      step.kind === "Canceled" ||
      outcomes.some((outcome) => outcome.to.kind === "needs_info");
    save(
      {
        who,
        ...(!asks && {
          outcomes: [
            ...outcomes,
            {
              id: crypto.randomUUID(),
              name: "Missing info",
              to: { kind: "needs_info" },
            },
          ],
        }),
      },
      () => {},
    );
  }

  async function addCheckout(to: Project) {
    try {
      const path = await chooseFolder({
        directory: true,
        title: "Choose the checkout folder",
      });
      if (!path) return;
      await client.registerCheckout(to.id, path);
      await wrote();
    } catch (reason) {
      const failure = describeFailure(reason, "register the checkout");
      show({ tone: "error", message: `${failure.title}. ${failure.sentence}` });
    }
  }

  const checks =
    owner?.kind === "agent" &&
    owner.access === "check" &&
    (step.outcomes ?? []).filter(({ to }) => to.kind === "step").length > 1;

  const note = owner?.kind === "agent" && [
    template?.note,
    // What the access reaches is said when it is allowed, not in a template.
    !template && ACCESS.find(({ value }) => value === owner.access)?.does,
    !template && commandReach(app, owner.access),
    !template &&
      app &&
      chosen &&
      (app.unattended === null
        ? `${app.name} works only in Chats you drive, so you start ${chosen.name} from the ticket.`
        : owner.access !== "read" && REFUSED),
    automatic &&
      !offHere &&
      (template
        ? "This start stays off until you turn it on."
        : `${name} starts once for each ticket that arrives. Tickets already there stay as they are.`),
  ];

  return (
    <section className="flow-panel-section wf-who" aria-labelledby={heading}>
      <div className="wf-who-row">
        <span id={heading} className="text-muted-foreground">
          Who
        </span>
        <Select value={label} disabled={busy} onValueChange={changeOwner}>
          <SelectTrigger
            ref={picker}
            size="sm"
            variant="filled"
            className="w-full min-w-0"
            aria-labelledby={heading}
          >
            <SelectValue>
              {agentId ? (
                chosen ? (
                  <>
                    <AgentFace agent={chosen} size={18} />
                    <span>{chosen.name}</span>
                    <span className="truncate text-muted-foreground">
                      {chosen.description}
                    </span>
                  </>
                ) : (
                  "Agent unavailable"
                )
              ) : owner?.kind === "holder" ? (
                "Whoever has it"
              ) : owner?.kind === "nobody" ? (
                "Nobody"
              ) : (
                "You"
              )}
            </SelectValue>
          </SelectTrigger>
          <SelectContent
            onEscapeKeyDown={() => {
              returnToPicker.current = true;
            }}
            onCloseAutoFocus={(event) => {
              if (!returnToPicker.current) return;
              returnToPicker.current = false;
              event.preventDefault();
              picker.current?.focus({ preventScroll: true });
            }}
            onKeyDown={(event) => {
              if (event.key === "Escape") event.stopPropagation();
            }}
          >
            {agents.length > 0 && (
              <>
                <SelectGroup>
                  <SelectLabel>
                    {template ? "Its Agents" : "Personal Agents"}
                  </SelectLabel>
                  {agents.map((agent) => (
                    <SelectItem key={agent.id} value={`agent:${agent.id}`}>
                      <span className="wf-who-choice">
                        <AgentFace agent={agent} size={20} />
                        <span>
                          {agent.name}
                          <small>
                            {[agent.description, appOf(agent)?.name]
                              .filter(Boolean)
                              .join(" · ")}
                          </small>
                        </span>
                      </span>
                    </SelectItem>
                  ))}
                </SelectGroup>
                <SelectSeparator />
              </>
            )}
            <SelectItem value="you">
              <span className="wf-who-choice">
                <DesktopIcon name="User" size={14} />
                <span>
                  You
                  <small>
                    It waits for you, and shows in your Inbox when an Agent
                    brings it.
                  </small>
                </span>
              </span>
            </SelectItem>
            <SelectItem value="holder">
              <span className="wf-who-choice">
                <DesktopIcon name="Users" size={14} />
                <span>
                  Whoever has it
                  <small>
                    The person or Agent who already has the ticket keeps it.
                  </small>
                </span>
              </span>
            </SelectItem>
            <SelectItem value="nobody">
              <span className="wf-who-choice">
                <DesktopIcon name="Network" size={14} />
                <span>
                  Nobody
                  <small>It waits for the tickets that block it.</small>
                </span>
              </span>
            </SelectItem>
            {agentId && !chosen && (
              <SelectItem value={label} disabled>
                Agent unavailable
              </SelectItem>
            )}
          </SelectContent>
        </Select>
      </div>
      {notSetUp && (
        <p className="flow-panel-note wf-who-stuck">
          <StatusDot tone="attention" size={6} />
          <span>
            {appName} isn’t set up on this computer, so {chosen.name} can’t
            start. Tickets wait here. You can choose another Agent, or do this
            step yourself.{" "}
            {settings && (
              <Button
                variant="link"
                size="inline"
                onClick={() => settings("agents")}
              >
                Set up {appName}
              </Button>
            )}
          </span>
        </p>
      )}
      {noFolder && (
        <p className="flow-panel-note wf-who-stuck">
          <StatusDot tone="attention" size={6} />
          <span>
            {project.name} has no folder on this computer, so {chosen.name}{" "}
            can’t start there. Its tickets wait here.{" "}
            <Button
              variant="link"
              size="inline"
              onClick={() => void addCheckout(project)}
            >
              Choose a folder…
            </Button>
          </span>
        </p>
      )}
      {owner?.kind === "agent" && (
        <>
          {checks && (
            <p className="flow-panel-note">
              Whoever did the work can’t be the one who checks it.
            </p>
          )}
          <div className="wf-who-row">
            <span id={startHeading} className="text-muted-foreground">
              Start
            </span>
            <SegmentedControl
              aria-labelledby={startHeading}
              className="w-full"
              value={owner.starts}
              onValueChange={(starts) => chooseStart(starts)}
              options={[
                { value: "by_hand", label: "Manual", disabled: busy },
                {
                  value: "by_itself",
                  label: "Automatic",
                  icon: <DesktopIcon name="Zap" size={14} />,
                  disabled: busy || driveOnly,
                },
              ]}
            />
          </div>
          {offHere && (
            <p className="flow-panel-note wf-who-stuck">
              <StatusDot tone="attention" size={6} />
              <span>
                {name} is switched off for this step on this computer.{" "}
                <Button
                  variant="link"
                  size="inline"
                  busy={switching.busy}
                  onClick={() =>
                    switching.set(
                      [
                        {
                          step_id: here.step_id,
                          workflow_id: here.workflow_id,
                        },
                      ],
                      true,
                    )
                  }
                >
                  Switch on
                </Button>
              </span>
            </p>
          )}
          {!template && (
            <div className="wf-who-row">
              <span id={accessHeading} className="text-muted-foreground">
                Access
              </span>
              <Select
                value={owner.access}
                disabled={busy}
                onValueChange={(access) =>
                  save(
                    { who: { ...owner, access: access as Access } },
                    () => {},
                  )
                }
              >
                <SelectTrigger
                  size="sm"
                  variant="filled"
                  className="w-full min-w-0"
                  aria-labelledby={accessHeading}
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent
                  onKeyDown={(event) => {
                    if (event.key === "Escape") event.stopPropagation();
                  }}
                >
                  {ACCESS.map(({ value, label }) => (
                    <SelectItem key={value} value={value}>
                      {label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          )}
          <p className="flow-panel-note">
            {note && note.filter(Boolean).join(" ")}
          </p>
          {automatic && here && openAutomation && (
            <Button
              variant="link"
              size="inline"
              className="self-start"
              onClick={() => openAutomation(`step:${here.step_id}`)}
            >
              Open in Automations
            </Button>
          )}
        </>
      )}
      {(owner?.kind === "agent" || owner?.kind === "holder") && (
        <>
          <label className="wf-who-says">
            <span className="text-muted-foreground">
              Instructions for this step
            </span>
            <Textarea
              value={says}
              disabled={busy}
              onChange={(event) => setDraft(event.currentTarget.value)}
              // A template's draft saves itself.
              onBlur={() => {
                if (template && draft !== undefined && says !== step.says)
                  save({ says }, () => setDraft(undefined));
              }}
            />
          </label>
          {!template && draft !== undefined && draft !== (step.says ?? "") && (
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() => save({ says }, () => setDraft(undefined))}
            >
              Save instructions
            </Button>
          )}
        </>
      )}
      <SwitchOnQuestion
        raises={
          asking && step.id
            ? [
                {
                  step: "this step",
                  agent: name,
                  access: asking,
                  reach: commandReach(app, asking),
                },
              ]
            : null
        }
        busy={busy}
        onCancel={() => setAsking(undefined)}
        onAllow={() => {
          if (owner?.kind !== "agent" || !asking) return;
          save(
            { who: { ...owner, starts: "by_itself", access: asking } },
            () => {},
          );
          setAsking(undefined);
        }}
      />
      {switching.question}
    </section>
  );
}
