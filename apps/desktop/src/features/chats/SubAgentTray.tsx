import {
  useCallback,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import {
  CircleAlert,
  CircleCheck,
  CirclePause,
  CornerUpRight,
  LoaderCircle,
  MessageCircleQuestionMark,
  Square,
  Unplug,
} from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Spinner } from "@/components/ui/spinner";
import { StatusDot } from "@/components/ui/status-dot";
import { Textarea } from "@/components/ui/textarea";
import { useChatClient, type TranscriptItem } from "@/features/chats/client";
import { ActivityDock } from "@/features/chats/ActivityDock";
import { DockSlot } from "@/features/chats/DockSlot";
import { focusFirstChoice } from "@/features/chats/dock-focus";
import { draftOf } from "@/features/chats/drafts";
import {
  askerOf,
  prioritizeRequest,
  requestAskerTitle,
  type PendingRequest,
} from "@/features/chats/model";
import { subAgentDraftOf } from "@/features/chats/sub-agent-drafts";
import type { SubAgentViewData } from "@/features/chats/sub-agents";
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
  running: LoaderCircle,
  completed: CircleCheck,
  failed: CircleAlert,
  stopped: CirclePause,
  lost: Unplug,
} as const;

const STOPPED_BY = {
  person: "By you",
  ticketd: "By ticketd",
  main_agent: "By the main agent",
} as const;

/** What the Chat can still do about a sub-agent that ended badly. */
const WAY_ON: Partial<Record<SubAgentViewData["agent"]["status"], string>> = {
  failed: "Main Chat can try it again.",
  lost: "Main Chat can carry on from here.",
};

/** The selected sub-agent's status and actions share the Chat composer tray. */
export function SubAgentTray({
  view,
  items,
  onReview,
  onBack,
  focusConversation,
  target,
}: {
  view: SubAgentViewData;
  /** Every item of the Chat. */
  items: TranscriptItem[];
  /** Goes to the agent that needs the person: a sub-agent's id, or null for the main agent (the Chat). */
  onReview: (agent: string | null, requestId: string) => void;
  focusConversation: () => void;
  /** Goes to the Chat. */
  onBack: () => void;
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
  const running = agent.status === "running";
  const stoppable = running && agent.capabilities.stop;
  const approval = own[0]?.request === "approval";
  const question = own[0]?.request === "question";
  const status = approval
    ? "Needs approval"
    : question
      ? "Question"
      : agent.status === "completed" && !agent.capabilities.end
        ? "Ended with the turn"
        : OUTCOME[agent.status];
  const Icon = question ? MessageCircleQuestionMark : STATUS_ICON[agent.status];
  const detail =
    running && !own[0]
      ? agent.current_step
      : agent.status === "stopped" && agent.stopped_by
        ? STOPPED_BY[agent.stopped_by]
        : undefined;
  const [stopping, setStopping] = useState(false);
  const [stopError, setStopError] = useState<FailureDescription | null>(null);
  const focusedAction = useRef<string | undefined>(undefined);
  const actionRef = useCallback((button: HTMLButtonElement | null) => {
    if (!button) return;
    // Approval moves these same actions into the request header. Keep the
    // person's focus on the equivalent action through that change.
    if (focusedAction.current === button.type) {
      focusedAction.current = undefined;
      if (document.activeElement === document.body)
        button.focus({ preventScroll: true });
    }
    return () => {
      if (document.activeElement === button)
        focusedAction.current = button.type;
    };
  }, []);
  useLayoutEffect(() => {
    if (
      (focusedAction.current === "button" && !stoppable) ||
      (focusedAction.current === "submit" && !directInput)
    )
      focusedAction.current = undefined;
  }, [stoppable, directInput]);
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
    <Button
      ref={actionRef}
      type="button"
      variant="ghost"
      size="compact"
      aria-label={`Stop ${agent.title}`}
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
      Stop
    </Button>
  );
  const verb = running ? "Steer" : "Send";
  const actions = (stoppable || directInput) && (
    <span className="chat-subagent-actions">
      {stopButton}
      {directInput && (
        <Button
          ref={actionRef}
          type="submit"
          form={formId}
          variant={running ? "secondary" : "default"}
          size="compact"
          disabled={!text.trim()}
          busy={sending}
          aria-label={`${verb} ${agent.title}`}
        >
          {running && <CornerUpRight aria-hidden />}
          {verb}
        </Button>
      )}
    </span>
  );
  const refusal = sendError && (
    <div id={errorId} className="chat-subagent-error">
      <FailureAlert size="compact" failure={sendError} />
    </div>
  );
  const wayOn =
    !actions && chat.retention !== "trashed" ? WAY_ON[agent.status] : undefined;
  const statusFoot = !approval && (
    <div className="chat-subagent-foot">
      <span className="chat-subagent-foot-words">
        {running && !question ? (
          <Spinner size={12} />
        ) : (
          <Icon size={12} className="shrink-0" aria-hidden />
        )}
        <span className="font-medium text-foreground" aria-hidden>
          {status}
        </span>
        {detail && <span className="text-muted-foreground">{detail}</span>}
        {wayOn && <span className="text-muted-foreground">{wayOn}</span>}
      </span>
      {actions}
      {wayOn && (
        <span className="chat-subagent-actions">
          <Button type="button" variant="ghost" size="compact" onClick={onBack}>
            Back to Main Chat
          </Button>
        </span>
      )}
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
        <ActivityDock
          chat={chat}
          showQueue={false}
          dockRef={dock}
          requests={own}
          focusTarget={target ?? null}
          asker={{ agents: chat.sub_agents }}
          answerDrafts={answerDrafts}
          questionDrafts={drafts}
          approvalHeading={{ label: "Needs approval", actions }}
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
