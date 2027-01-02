/** The card of a ticket whose step an Agent works: waits, starts, works, stopped. */
import { useContext, useState } from "react";
import { open as chooseFolder } from "@tauri-apps/plugin-dialog";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Spinner } from "@/components/ui/spinner";
import { useStatusLine } from "@/components/ui/use-status-line";
import { AgentFace } from "@/features/agents/AgentFace";
import type { Agent } from "@/features/agents/client";
import { agentsRead } from "@/features/agents/reads-boot";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { useChatRequests } from "@/features/chats/use-chats";
import { describeFailure } from "@/lib/api/describe-failure";
import { client } from "@/lib/api/client";
import { stepsClient, type StepState } from "@/lib/api/steps";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { ChatDoing } from "./TicketAgentCard";
import { useOpenTicketAgentChat } from "./ticket-agent-state";
import { Elapsed } from "./TicketAgentsLabel";
import { projectsRead } from "./ticket-workspace-reads";
import type { Ticket } from "@/lib/api/client";
import { stepWords, type StepAction } from "./step-words";

export function StepCard({
  step,
  ticket,
  compact,
  active,
  onActed,
  select,
}: {
  step: StepState;
  ticket: Ticket;
  /** One line above the newest update. */
  compact: boolean;
  active: boolean;
  /** The button that was pressed is about to leave. */
  onActed: () => void;
  select: (reference: string) => void;
}) {
  const agents = useRead(agentsRead, null).value;
  const projects = useRead(projectsRead, undefined).value;
  const agent = agents?.find(({ id }) => id === step.agent);
  const catalog = useHarnessCatalog();
  const harness = catalog.find(({ id }) => id === agent?.runs_with.harness);
  const settings = useContext(SettingsNavigation);
  const { requestChat } = useChatRequests();
  const wrote = useWrote();
  const { show } = useStatusLine();
  const [busy, setBusy] = useState(false);
  const project = projects?.find(({ id }) => id === ticket.project_id);
  const { setOrigin, openChat } = useOpenTicketAgentChat(
    null,
    ticket.reference,
    active && Boolean(step.chat_id),
    step.chat_id
      ? { chatId: step.chat_id, retention: "active" as const }
      : undefined,
  );
  const names = {
    agent: agent?.name ?? "The Agent",
    step: ticket.place?.step.name ?? ticket.status,
    project: project?.name ?? null,
    app: harness?.name ?? agent?.runs_with.harness ?? "Its app",
    driveOnly: harness !== undefined && harness.unattended === null,
    automatic:
      ticket.place?.step.who?.kind === "agent" &&
      ticket.place.step.who.starts === "by_itself",
  };
  const words = stepWords(step, names);
  if (!words) return null;

  /** One write at a time; a refusal says why and leaves the card as it was. */
  async function act(doing: string, write: () => Promise<void>) {
    setBusy(true);
    try {
      await write();
      onActed();
      await wrote();
    } catch (reason) {
      const failure = describeFailure(reason, doing);
      show({
        tone: "error",
        message: `${failure.title}. ${failure.sentence}`,
      });
    } finally {
      setBusy(false);
    }
  }
  const start = (agentId?: string) =>
    void act("start the Agent", async () => {
      const started = await stepsClient.start(crypto.randomUUID(), {
        reference: step.reference,
        visit: step.visit,
        ...(agentId && { agent: agentId }),
      });
      // An app that works only with you: its Chat is yours to write in.
      if (started.kind === "yours_to_drive" && started.chat_id)
        requestChat({
          kind: "open",
          chatId: started.chat_id,
          retention: "active",
          from: ticket.reference,
          beside: true,
        });
    });
  const automations = async () =>
    (await import("@/features/automations/client")).automationsClient;

  const canTakeOver = ({ id }: Agent) =>
    id !== step.agent && !step.own_work.includes(id);

  function button(action: StepAction) {
    const ghost = compact ? ("ghost" as const) : ("outline" as const);
    switch (action.kind) {
      case "start":
        return (
          <Button
            key={action.label}
            size="compact"
            variant={compact ? "ghost" : "default"}
            busy={busy}
            onClick={() => start()}
          >
            <DesktopIcon
              name={
                action.label === "Start again" || action.label === "Check again"
                  ? "RotateCw"
                  : "Play"
              }
              size={14}
              data-icon="inline-start"
            />
            {action.label}
          </Button>
        );
      case "undo":
      case "cancel":
        return (
          <Button
            key={action.kind}
            size="compact"
            variant={ghost}
            busy={busy}
            onClick={() =>
              void act("keep the Agent from starting", async () => {
                await (await automations()).stopRun(step.run ?? "");
              })
            }
          >
            {action.kind === "undo" ? "Undo" : "Don’t start"}
          </Button>
        );
      case "stop":
        return (
          <Button
            key="stop"
            size="compact"
            variant={ghost}
            busy={busy}
            onClick={() =>
              void act("stop the Agent", async () => {
                await (await automations()).stopRun(step.run ?? "");
              })
            }
          >
            <DesktopIcon name="Square" size={14} data-icon="inline-start" />
            Stop
          </Button>
        );
      case "dismiss":
        return (
          <IconButton
            key="dismiss"
            label="Dismiss"
            size="icon-sm"
            disabled={busy}
            onClick={() =>
              void act("dismiss this", async () => {
                await (await automations()).dismissRun(step.run ?? "");
              })
            }
          >
            <DesktopIcon name="X" size={14} aria-hidden="true" />
          </IconButton>
        );
      case "open_chat":
        return (
          <Button
            key="open_chat"
            size="compact"
            variant={ghost}
            onClick={openChat}
            aria-keyshortcuts={ariaKeyShortcuts("ticket-agent-chat")}
          >
            Open Chat
            <ButtonKeyHint>{shortcutLabel("ticket-agent-chat")}</ButtonKeyHint>
          </Button>
        );
      case "open_ticket":
        return (
          <Button
            key={action.reference}
            size="compact"
            variant="ghost"
            onClick={() => select(action.reference)}
          >
            Open {action.reference}
          </Button>
        );
      case "choose_folder":
        return project ? (
          <Button
            key="folder"
            size="compact"
            variant={ghost}
            busy={busy}
            onClick={() =>
              void act("register the checkout", async () => {
                const path = await chooseFolder({
                  directory: true,
                  title: "Choose the checkout folder",
                });
                if (path) await client.registerCheckout(project.id, path);
              })
            }
          >
            Choose a folder…
          </Button>
        ) : null;
      case "set_up":
        return settings ? (
          <Button
            key="set_up"
            size="compact"
            variant={ghost}
            onClick={() => settings("agents")}
          >
            Set up {action.app}
          </Button>
        ) : null;
      case "choose_agent":
        return (
          <DropdownMenu key="choose_agent">
            <DropdownMenuTrigger asChild>
              <Button size="compact" variant={ghost} busy={busy}>
                Choose another Agent
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {(agents ?? []).filter(canTakeOver).map((other: Agent) => (
                <DropdownMenuItem
                  key={other.id}
                  onSelect={() => start(other.id)}
                >
                  <AgentFace agent={other} size={18} />
                  {other.name}
                </DropdownMenuItem>
              ))}
            </DropdownMenuContent>
          </DropdownMenu>
        );
    }
  }

  const working = step.standing.kind === "working" && !step.standing.driven;
  // Nobody works at a step that only waits: the line stands alone.
  const who = step.agent ? (agent?.name ?? "The Agent") : null;
  const face = agent && (
    <AgentFace
      agent={agent}
      size={step.standing.kind === "stopped" ? 18 : 20}
    />
  );
  if (compact) {
    return (
      <div ref={setOrigin} className="ticket-review-ribbon-body">
        <div className="ticket-review-ribbon-row">
          <div
            className="ticket-review-ribbon-main"
            role="status"
            aria-atomic="true"
          >
            {working ? <Spinner size={12} aria-hidden="true" /> : face}
            {who && <span className="ticket-review-ribbon-who">{who}</span>}
            <span
              className="ticket-review-ribbon-detail"
              data-wrap={working ? undefined : ""}
            >
              {who && <span aria-hidden="true">· </span>}
              {working ? (
                <Doing step={step} fallback={who ? "Working" : words.line} />
              ) : step.standing.kind === "waits" &&
                step.standing.reason.kind === "too_often" ? (
                `Not started. ${words.line}`
              ) : step.standing.kind === "waits" &&
                step.standing.reason.kind === "you_start" &&
                words.line.endsWith("when you start it.") ? (
                // The button beside it says the rest.
                words.state
              ) : (
                words.line
              )}
            </span>
          </div>
          <div className="ticket-review-ribbon-actions">
            {words.actions.map(button)}
          </div>
        </div>
      </div>
    );
  }
  const lead = words.actions.filter((action) => action.kind === "open_chat");
  const trail = words.actions.filter((action) => action.kind !== "open_chat");
  return (
    <div ref={setOrigin} className="ticket-agent-content">
      <div className="ticket-decision-sheet">
        <div className="ticket-agent-content" role="status" aria-atomic="true">
          <div className="ticket-decision-byline ticket-work-byline">
            <span className="ticket-decision-line">
              {face}
              <span className="text-foreground">{who ?? names.step}</span>
            </span>
            <span className="ticket-decision-line ticket-work-trailing">
              {working && <Spinner size={12} aria-hidden="true" />}
              {words.state}
            </span>
          </div>
          <p className="ticket-decision-byline">{words.line}</p>
          {working && step.chat_id && (
            <p className="ticket-decision-byline">
              <ChatDoing chatId={step.chat_id} />
            </p>
          )}
        </div>
      </div>
      {words.actions.length > 0 && (
        <div className="ticket-decision-lip">
          <div className="ticket-decision-row">
            {lead.map(button)}
            <div className="ticket-decision-row ticket-work-trailing">
              {trail.map(button)}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

/** What the Agent is at and for how long, from its Chat when there is one. */
function Doing({ step, fallback }: { step: StepState; fallback: string }) {
  const since =
    step.standing.kind === "working" ? step.standing.since : undefined;
  if (step.chat_id)
    return (
      <ChatDoing
        chatId={step.chat_id}
        fallback={fallback}
        {...(since && { since })}
      />
    );
  return (
    <>
      {fallback}
      {since && <Elapsed started={since} />}
    </>
  );
}
