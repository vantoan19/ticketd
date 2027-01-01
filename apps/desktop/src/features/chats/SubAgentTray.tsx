import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import {
  ArrowUp,
  Check,
  CirclePause,
  CornerUpRight,
  MessageCircleQuestionMark,
  Square,
  Unplug,
  X,
} from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Spinner } from "@/components/ui/spinner";
import { StatusDot } from "@/components/ui/status-dot";
import { Textarea } from "@/components/ui/textarea";
import { useChatClient, type TranscriptItem } from "@/features/chats/client";
import { ActivityDock } from "@/features/chats/ActivityDock";
import {
  ConnectorLogosContext,
  useInstalledConnectorLogos,
} from "@/features/settings/plugins/connector-logos";
import { DockSlot } from "@/features/chats/DockSlot";
import { focusFirstChoice } from "@/features/chats/dock-focus";
import { draftOf } from "@/features/chats/drafts";
import {
  askerOf,
  duration,
  prioritizeRequest,
  requestAskerTitle,
  type PendingRequest,
} from "@/features/chats/model";
import { subAgentDraftOf } from "@/features/chats/sub-agent-drafts";
import type { SubAgentViewData } from "@/features/chats/sub-agents";
import { useNow } from "@/features/chats/use-now";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

const OUTCOME = {
  running: "Working",
  completed: "Completed",
  failed: "Failed",
  stopped: "Stopped",
  lost: "Contact lost",
} as const;

const STATUS_ICON = {
  completed: Check,
  failed: X,
  stopped: CirclePause,
  lost: Unplug,
} as const;

const STOPPED_BY = {
  person: "By you",
  ticketd: "By ticketd",
  main_agent: "By the main agent",
} as const;

/** Guidance sentence shown in the read-only sub-agent foot; hidden at 480 px. */
const FOOT_HINT: Record<SubAgentViewData["agent"]["status"], string> = {
  running: "To change its work, message the main agent.",
  completed: "To ask more, message the main agent.",
  failed: "To try again, message the main agent.",
  stopped: "To ask more, message the main agent.",
  lost: "To carry on, message the main agent.",
};

/** The selected sub-agent's status and actions share the Chat composer tray. */
export function SubAgentTray({
  view,
  items,
  onReview,
  focusConversation,
  target,
}: {
  view: SubAgentViewData;
  /** Every item of the Chat. */
  items: TranscriptItem[];
  /** Goes to the agent that needs the person: a sub-agent's id, or null for the main agent (the Chat). */
  onReview: (agent: string | null, requestId: string) => void;
  focusConversation: () => void;
  target?: { id: string; n: number } | undefined;
}) {
  const client = useChatClient();
  const { agent, chat } = view;
  const child = agent.native_id ?? agent.id;
  const directInput =
    agent.capabilities.direct_message === true && chat.retention !== "trashed";
  const message = subAgentDraftOf(client, chat.id, child);
  const {
    text,
    sending,
    failure: sendError,
  } = useSyncExternalStore(message.subscribe, message.snapshot);
  const formId = useId();
  const errorId = useId();
  const input = useRef<HTMLTextAreaElement>(null);
  const dock = useRef<HTMLDivElement>(null);
  const leaveRequest = () => {
    if (input.current) input.current.focus({ preventScroll: true });
    else focusConversation();
  };
  const drafts = draftOf(client, chat.id).questions;
  const answerDrafts = useSyncExternalStore(drafts.subscribe, drafts.snapshot);
  const pending = items.filter(
    (item): item is PendingRequest =>
      item.kind === "request" && item.state === "pending",
  );
  const own = prioritizeRequest(
    pending.filter((request) => request.owner === agent.id),
    target?.id,
  );
  const other = pending.find((request) => request.owner !== agent.id);
  const logos = useInstalledConnectorLogos(
    own.some((request) =>
      request.connector_approval?.connector?.startsWith("plugin:"),
    ),
  );
  const running = agent.status === "running";
  const now = useNow(running && !own[0]);
  const elapsed =
    (running ? now : Date.parse(agent.ended_at ?? "")) -
    Date.parse(agent.started_at);
  const clock =
    Number.isFinite(elapsed) && elapsed >= 1000 ? duration(elapsed) : undefined;
  const stoppable = running && agent.capabilities.stop;
  const question = own[0]?.request === "question";
  const endedWithTurn = agent.status === "completed" && !agent.capabilities.end;
  const status =
    own[0]?.request === "approval"
      ? "Needs approval"
      : question
        ? "Question"
        : endedWithTurn
          ? "Ended with the turn"
          : OUTCOME[agent.status];
  const Icon = question
    ? MessageCircleQuestionMark
    : agent.status === "running"
      ? null
      : STATUS_ICON[agent.status];
  const leadText = (() => {
    if (own[0] || endedWithTurn) return status;
    if (directInput) {
      if (running) return "Working";
      if (agent.status === "completed")
        return clock ? `Finished in ${clock}` : "Finished";
      if (agent.status === "failed")
        return clock ? `Failed after ${clock}` : "Failed";
      if (agent.status === "stopped")
        return clock ? `Stopped after ${clock}` : "Stopped";
      return clock ? `Contact lost after ${clock}` : "Contact lost";
    }
    if (running) return clock ? `Working for ${clock}.` : "Working.";
    if (agent.status === "completed")
      return clock ? `Finished in ${clock}.` : "Finished.";
    if (agent.status === "failed")
      return clock ? `Failed after ${clock}.` : "Failed.";
    if (agent.status === "stopped")
      return clock ? `Stopped after ${clock}.` : "Stopped.";
    return clock ? `Contact lost after ${clock}.` : "Contact lost.";
  })();
  const detail =
    running && !own[0] && directInput
      ? agent.current_step
      : agent.status === "stopped" && agent.stopped_by
        ? STOPPED_BY[agent.stopped_by]
        : undefined;
  const hint =
    !directInput && !own[0] && !endedWithTurn && chat.retention !== "trashed"
      ? FOOT_HINT[agent.status]
      : undefined;
  const [stopping, setStopping] = useState(false);
  const [stopError, setStopError] = useState<FailureDescription | null>(null);
  const acted = useRef<{ kind: "stop" | "send"; element: Element } | null>(
    null,
  );
  useLayoutEffect(() => {
    const action = acted.current;
    if (!action || (action.kind === "stop" ? stoppable : directInput)) return;
    const origin = action.element;
    acted.current = null;
    if (
      origin &&
      (!origin.isConnected || origin.closest("[inert]")) &&
      (document.activeElement === origin ||
        document.activeElement === document.body)
    ) {
      if (input.current) input.current.focus({ preventScroll: true });
      else focusConversation();
    }
  }, [directInput, focusConversation, stoppable]);
  const submit = () => {
    if (!directInput || sending || !text.trim()) return;
    const active = document.activeElement;
    if (
      active &&
      (active === input.current ||
        (active instanceof HTMLButtonElement && active.form?.id === formId))
    )
      acted.current = { kind: "send", element: active };
    void message.send((draft) => client.sendSubAgent(chat.id, child, draft));
  };
  const who = other
    ? (requestAskerTitle(other, chat.sub_agents) ?? chat.harness.name)
    : "";
  const stopButton = stoppable && (
    <IconButton
      type="button"
      size="icon-compact"
      tooltipSide="top"
      label={`Stop ${agent.title}`}
      busy={stopping}
      onClick={(event) => {
        if (stopping) return;
        const button = event.currentTarget;
        if (document.activeElement === button)
          acted.current = { kind: "stop", element: button };
        setStopping(true);
        setStopError(null);
        void client.stopSubAgent(chat.id, agent.id).then(
          () => setStopping(false),
          (reason: unknown) => {
            if (acted.current?.kind === "stop") acted.current = null;
            setStopping(false);
            setStopError(describeFailure(reason, `stop ${agent.title}`));
          },
        );
      }}
    >
      <Square className="chat-stop-mark" fill="currentColor" aria-hidden />
    </IconButton>
  );
  const verb = running ? "Steer" : "Send";
  const actions = (stoppable || directInput) && (
    <span className="chat-subagent-actions">
      {stopButton}
      {directInput && (
        <IconButton
          type="submit"
          form={formId}
          size="icon-compact"
          tooltipSide="top"
          disabled={!text.trim()}
          busy={sending}
          label={`${verb} ${agent.title}`}
        >
          {running ? <CornerUpRight aria-hidden /> : <ArrowUp aria-hidden />}
        </IconButton>
      )}
    </span>
  );
  const refusal = sendError && (
    <div id={errorId} className="chat-subagent-error">
      <FailureAlert size="compact" failure={sendError} />
    </div>
  );
  const statusFoot = (
    <div className="chat-subagent-foot">
      <span className="chat-subagent-foot-words">
        {own[0]?.request === "approval" ? (
          <StatusDot tone="attention" size={6} />
        ) : running && !question ? (
          <Spinner size={14} />
        ) : (
          Icon && (
            <Icon
              size={14}
              className={
                agent.status === "failed" && !own[0]
                  ? "chat-subagent-foot-error shrink-0"
                  : "shrink-0"
              }
              aria-hidden
            />
          )
        )}
        <span className="chat-subagent-foot-lead" aria-hidden>
          {leadText}
        </span>
        {detail && <span className="text-muted-foreground">{detail}</span>}
        {hint && (
          <span className="chat-subagent-foot-hint text-muted-foreground">
            {hint}
          </span>
        )}
      </span>
      {actions}
    </div>
  );
  return (
    <div className="chat-tray">
      <span
        className="sr-only"
        role="status"
        aria-live="polite"
        aria-atomic="true"
      >
        {status}
      </span>
      <DockSlot className="chat-tray-top">
        <ConnectorLogosContext value={logos}>
          <ActivityDock
            chat={chat}
            showQueue={false}
            dockRef={dock}
            requests={own}
            focusTarget={target ?? null}
            asker={{ agents: chat.sub_agents }}
            answerDrafts={answerDrafts}
            questionDrafts={drafts}
            lead={
              other && (
                <section className="chat-needs-elsewhere">
                  <StatusDot tone="attention" size={6} />
                  <span>
                    <strong>{who}</strong> needs you
                  </span>
                  <span className="chat-spacer" />
                  <Button
                    variant="ghost"
                    size="compact"
                    data-sub-agent="needs-you"
                    onClick={() =>
                      onReview(
                        askerOf(other, chat.sub_agents)?.id ?? null,
                        other.id,
                      )
                    }
                  >
                    Review
                  </Button>
                </section>
              )
            }
            onAnswer={(requestId, answer) =>
              client.answer(chat.id, requestId, answer)
            }
            onLeave={leaveRequest}
          />
        </ConnectorLogosContext>
      </DockSlot>
      {directInput && (
        <form
          id={formId}
          className="chat-composer"
          onSubmit={(event) => {
            event.preventDefault();
            submit();
          }}
        >
          {refusal}
          <Textarea
            ref={input}
            rows={1}
            aria-label={`Message ${agent.title}`}
            placeholder={`Message ${agent.title}`}
            aria-invalid={!!sendError || undefined}
            aria-describedby={sendError ? errorId : undefined}
            value={text}
            readOnly={sending}
            onChange={(event) => message.setText(event.currentTarget.value)}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return;
              if (
                event.key === "ArrowUp" &&
                own.length &&
                !text &&
                !event.shiftKey
              ) {
                event.preventDefault();
                focusFirstChoice(dock.current);
              }
              if (
                event.key === "Enter" &&
                !event.shiftKey &&
                !event.altKey &&
                !event.ctrlKey &&
                !event.metaKey
              ) {
                event.preventDefault();
                submit();
              }
            }}
          />
          {statusFoot}
        </form>
      )}
      {!directInput && statusFoot}
      {!directInput && refusal}
      {stopError && (
        <div className="chat-subagent-error">
          <FailureAlert size="compact" failure={stopError} />
        </div>
      )}
    </div>
  );
}
