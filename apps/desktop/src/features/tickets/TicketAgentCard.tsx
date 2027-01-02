import { RecordOriginLine } from "./RecordOriginLine";
import {
  useContext,
  useEffect,
  useEffectEvent,
  useId,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { ArrowUpRight, History, X } from "@/lib/icons";
import { Spinner } from "@/components/ui/spinner";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { Kbd } from "@/components/ui/kbd";
import { StatusDot } from "@/components/ui/status-dot";
import { Time } from "@/components/ui/time";
import { useStatusLine } from "@/components/ui/use-status-line";
import { HarnessMark } from "@/features/chats/HarnessMark";
import {
  ChatError,
  useChatClient,
  type ChatSummary,
  type TranscriptItem,
} from "@/features/chats/client";
import { stepWords } from "@/features/chats/model";
import { agentName, type TicketAgent } from "@/features/chats/ticket-agents";
import { useChat, useChatRequests } from "@/features/chats/use-chats";
import type { LatestUpdate } from "@/lib/api/progress";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { Elapsed, TicketAgentsLabel } from "./TicketAgentsLabel";
import { originLocation } from "./record-origin";
import { InspectingChatId } from "./navigation";
import { AgentContext } from "./ticket-agent-context";
import {
  agentTarget,
  chatTarget,
  openAgentChat,
  useOpenTicketAgentChat,
  type TicketAgentState,
} from "./ticket-agent-state";

export function TicketAgentCard({
  state,
  reference,
  active,
  compact,
  report,
  onOpenUpdate,
  onDismiss,
}: {
  state: TicketAgentState;
  reference: string;
  active: boolean;
  compact: boolean;
  report: LatestUpdate | null;
  onOpenUpdate: (id: string) => void;
  onDismiss: (id: string) => Promise<void>;
}) {
  const inspectingChatId = useContext(InspectingChatId);
  const first = state.kind === "working" ? state.agents[0] : undefined;
  const primaryChatId = chatTarget(state)?.chatId;
  const primaryIsInspecting = Boolean(
    inspectingChatId && primaryChatId === inspectingChatId,
  );
  const { openChat, setOrigin } = useOpenTicketAgentChat(
    state,
    reference,
    active && !primaryIsInspecting,
  );
  const filterOthers = (items: TicketAgent[]) =>
    inspectingChatId
      ? items.filter(
          (other) =>
            other.chat_id !== inspectingChatId && other.id !== inspectingChatId,
        )
      : items;
  if (compact && state.kind !== "request") {
    return (
      <div ref={setOrigin} className="ticket-review-ribbon-body">
        <CompactReviewRibbon
          state={state}
          reference={reference}
          report={report}
          hideOpenChat={primaryIsInspecting}
          filterOthers={filterOthers}
          openChat={openChat}
          onOpenUpdate={onOpenUpdate}
          onDismiss={onDismiss}
        />
      </div>
    );
  }
  const tracked =
    state.kind === "working" || state.kind === "interrupted"
      ? state.agents.find((agent) => agent.work)
      : undefined;
  if (tracked?.work) {
    const others =
      state.kind === "working" || state.kind === "interrupted"
        ? filterOthers([
            ...state.agents.filter((agent) => agent.id !== tracked.id),
            ...(state.kind === "working" ? (state.interrupted ?? []) : []),
          ])
        : [];
    return (
      <div ref={setOrigin} className="ticket-agent-content">
        <TrackedWork
          key={tracked.work.id}
          agent={tracked}
          work={tracked.work}
          others={others}
          reference={reference}
          activityId={report?.activity_id ?? tracked.work.id}
          hideOpenChat={primaryIsInspecting}
          openChat={openChat}
          onOpenUpdate={onOpenUpdate}
          onDismiss={onDismiss}
        />
      </div>
    );
  }
  const open = primaryIsInspecting ? null : (
    <Button
      variant={state.kind === "request" ? "ghost" : "outline"}
      size="compact"
      onClick={openChat}
      aria-keyshortcuts={ariaKeyShortcuts("ticket-agent-chat")}
    >
      Open Chat
      <Kbd aria-hidden="true">{shortcutLabel("ticket-agent-chat")}</Kbd>
    </Button>
  );
  return (
    <div ref={setOrigin} className="ticket-agent-content">
      {state.kind === "request" ? (
        <AgentRequest
          key={state.target.chatId}
          state={state}
          actions={
            <>
              {open}
              {report && (
                <Button
                  variant="ghost"
                  size="compact"
                  className="ms-auto"
                  onClick={() => onOpenUpdate(report.activity_id)}
                >
                  View recorded outcome
                </Button>
              )}
            </>
          }
        />
      ) : (
        <>
          {state.kind === "working" ? (
            <div className="ticket-decision-sheet">
              <div
                role="status"
                aria-live="polite"
                aria-atomic="true"
                className="ticket-agent-content"
              >
                {first ? (
                  <TicketAgentsLabel
                    agents={state.agents}
                    reference={reference}
                  />
                ) : (
                  state.chat && (
                    <WorkingChat key={state.chat.id} chat={state.chat} />
                  )
                )}
              </div>
            </div>
          ) : (
            state.kind !== "interrupted" && (
              <div className="ticket-decision-sheet">
                <p className="ticket-decision-line ticket-decision-title">
                  <StatusDot tone="neutral" size={6} />
                  {state.kind === "silent"
                    ? `No word from ${agentName(state.chat)} for ${state.minutes} min`
                    : `${agentName(state.chat)} stopped`}
                </p>
                <p className="ticket-decision-byline">
                  {state.kind === "silent"
                    ? "The turn is still running. Open Chat to see its last step."
                    : "The turn ended. Open Chat to see where it stopped."}
                </p>
              </div>
            )
          )}
          {open && (
            <div className="ticket-decision-lip">
              <div className="ticket-decision-row">{open}</div>
            </div>
          )}
        </>
      )}
    </div>
  );
}

function CompactReviewRibbon({
  state,
  reference,
  report,
  hideOpenChat,
  filterOthers,
  openChat,
  onOpenUpdate,
  onDismiss,
}: {
  state: Exclude<TicketAgentState, { kind: "request" }>;
  reference: string;
  report: LatestUpdate | null;
  hideOpenChat: boolean;
  filterOthers: (items: TicketAgent[]) => TicketAgent[];
  openChat: () => void;
  onOpenUpdate: (id: string) => void;
  onDismiss: (id: string) => Promise<void>;
}) {
  const { requestChat } = useChatRequests();
  const [dismissing, setDismissing] = useState<string | null>(null);
  async function dismiss(id: string) {
    setDismissing(id);
    await onDismiss(id);
    setDismissing(null);
  }
  const open = hideOpenChat ? null : (
    <Button
      variant="ghost"
      size="compact"
      onClick={openChat}
      aria-keyshortcuts={ariaKeyShortcuts("ticket-agent-chat")}
    >
      Open Chat
      <ButtonKeyHint>{shortcutLabel("ticket-agent-chat")}</ButtonKeyHint>
    </Button>
  );
  if (state.kind === "working" || state.kind === "interrupted") {
    const tracked = state.agents.find((agent) => agent.work);
    if (tracked?.work) {
      const work = tracked.work;
      const interrupted = work.state === "interrupted";
      const others = filterOthers([
        ...state.agents.filter((agent) => agent.id !== tracked.id),
        ...(state.kind === "working" ? (state.interrupted ?? []) : []),
      ]);
      const activityId = report?.activity_id ?? work.id;
      return (
        <>
          <div className="ticket-review-ribbon-row">
            <div
              className="ticket-review-ribbon-main"
              role="status"
              aria-atomic="true"
            >
              {interrupted ? (
                <StatusDot tone="attention" size={6} />
              ) : (
                <Spinner size={12} aria-hidden="true" />
              )}
              <span className="ticket-review-ribbon-who">
                {agentName(tracked)}
              </span>
              <span className="ticket-review-ribbon-detail">
                <span aria-hidden="true">· </span>
                {work.task}
                {interrupted && (
                  <>
                    <span aria-hidden="true"> · </span>
                    <span className="ticket-review-ribbon-state">
                      Interrupted
                    </span>
                  </>
                )}
                {work.unidentified_sub_agent && " · Sub-agent unidentified"}
              </span>
            </div>
            {(!hideOpenChat || interrupted) && (
              <div className="ticket-review-ribbon-actions">
                {interrupted && (
                  <Button
                    variant="ghost"
                    size="compact"
                    onClick={() => onOpenUpdate(activityId)}
                  >
                    <History data-icon="inline-start" aria-hidden="true" />
                    View Activity
                  </Button>
                )}
                {open}
                {interrupted && (
                  <IconButton
                    label="Dismiss"
                    size="icon-sm"
                    disabled={dismissing !== null}
                    onClick={() => void dismiss(work.id)}
                  >
                    <X aria-hidden="true" />
                  </IconButton>
                )}
              </div>
            )}
          </div>
          {others.map((other) => {
            const ended = other.work?.state === "interrupted" && other.work;
            return (
              <div className="ticket-decision-row" key={other.id}>
                <Button
                  variant="ghost"
                  size="compact"
                  onClick={() =>
                    requestChat(
                      openAgentChat(agentTarget(other), reference, true),
                    )
                  }
                >
                  <HarnessMark
                    harness={other.harness_id}
                    name={other.harness_name}
                    decorative
                  />
                  {agentName(other)}
                </Button>
                <span className="ticket-decision-byline">
                  {ended && "Interrupted · "}
                  {other.work?.task ?? other.title}
                </span>
                {ended && (
                  <IconButton
                    label={`Dismiss interrupted work by ${agentName(other)}`}
                    className="ms-auto"
                    size="icon-sm"
                    disabled={dismissing !== null}
                    onClick={() => void dismiss(ended.id)}
                  >
                    <X aria-hidden="true" />
                  </IconButton>
                )}
              </div>
            );
          })}
        </>
      );
    }
  }
  const first = state.kind === "working" ? state.agents[0] : undefined;
  return (
    <div className="ticket-review-ribbon-row">
      {state.kind === "working" ? (
        <div
          role="status"
          aria-live="polite"
          aria-atomic="true"
          className="ticket-review-ribbon-main"
        >
          <Spinner size={12} aria-hidden="true" />
          {first ? (
            <TicketAgentsLabel
              agents={state.agents}
              reference={reference}
              compact
            />
          ) : (
            state.chat && (
              <WorkingChat key={state.chat.id} chat={state.chat} compact />
            )
          )}
        </div>
      ) : (
        state.kind !== "interrupted" && (
          <div className="ticket-review-ribbon-main">
            <StatusDot tone="neutral" size={6} />
            <span className="ticket-review-ribbon-who">
              {state.kind === "silent"
                ? `No word from ${agentName(state.chat)} for ${state.minutes} min`
                : `${agentName(state.chat)} stopped`}
            </span>
            <span className="ticket-review-ribbon-detail">
              <span aria-hidden="true">· </span>
              {state.kind === "silent" ? "Turn still running" : "Turn ended"}
            </span>
          </div>
        )
      )}
      {open && <div className="ticket-review-ribbon-actions">{open}</div>}
    </div>
  );
}

function TrackedWork({
  agent,
  work,
  others,
  reference,
  activityId,
  hideOpenChat,
  openChat,
  onOpenUpdate,
  onDismiss,
}: {
  agent: TicketAgent;
  work: NonNullable<TicketAgent["work"]>;
  others: TicketAgent[];
  reference: string;
  activityId: string;
  hideOpenChat: boolean;
  openChat: () => void;
  onOpenUpdate: (id: string) => void;
  onDismiss: (id: string) => Promise<void>;
}) {
  const { requestChat } = useChatRequests();
  const [dismissing, setDismissing] = useState<string | null>(null);
  const interrupted = work.state === "interrupted";
  async function dismiss(id: string) {
    setDismissing(id);
    await onDismiss(id);
    setDismissing(null);
  }
  return (
    <>
      <div className="ticket-decision-sheet">
        <div className="ticket-agent-content" role="status" aria-atomic="true">
          <div className="ticket-decision-byline ticket-work-byline">
            <span className="ticket-decision-line">
              <HarnessMark
                harness={agent.harness_id}
                name={agent.harness_name}
                decorative
              />
              <span className="text-foreground">{agentName(agent)}</span>
              <span aria-hidden="true">·</span>
              <Time value={agent.started_at} />
            </span>
            <span className="ticket-decision-line ticket-work-trailing">
              {!interrupted && <Spinner size={12} aria-hidden="true" />}
              {interrupted ? "Interrupted" : "Working"}
            </span>
          </div>
          <p className="ticket-work-task">{work.task}</p>
          <RecordOriginLine parts={[originLocation(work.origin)]} />
          {work.unidentified_sub_agent && (
            <p className="ticket-decision-byline">Sub-agent unidentified</p>
          )}
        </div>
        {others.map((other) => {
          const ended = other.work?.state === "interrupted" && other.work;
          return (
            <div className="ticket-decision-row" key={other.id}>
              <Button
                variant="ghost"
                size="compact"
                onClick={() =>
                  requestChat(
                    openAgentChat(agentTarget(other), reference, true),
                  )
                }
              >
                <HarnessMark
                  harness={other.harness_id}
                  name={other.harness_name}
                  decorative
                />
                {agentName(other)}
              </Button>
              <span className="ticket-decision-byline">
                {ended && "Interrupted · "}
                {other.work?.task ?? other.title}
              </span>
              {ended && (
                <IconButton
                  label={`Dismiss interrupted work by ${agentName(other)}`}
                  className="ms-auto"
                  size="icon-sm"
                  disabled={dismissing !== null}
                  onClick={() => void dismiss(ended.id)}
                >
                  <X aria-hidden="true" />
                </IconButton>
              )}
            </div>
          );
        })}
      </div>
      {(!hideOpenChat || interrupted) && (
        <div className="ticket-decision-lip">
          <div className="ticket-decision-row">
            {!hideOpenChat && (
              <Button
                variant="outline"
                size="compact"
                onClick={openChat}
                aria-keyshortcuts={ariaKeyShortcuts("ticket-agent-chat")}
              >
                Open Chat
                <ArrowUpRight data-icon="inline-end" aria-hidden="true" />
              </Button>
            )}
            {interrupted && (
              <div className="ticket-decision-row ticket-work-trailing">
                <Button
                  variant="ghost"
                  size="compact"
                  onClick={() => onOpenUpdate(activityId)}
                >
                  <History data-icon="inline-start" aria-hidden="true" />
                  View Activity
                </Button>
                <IconButton
                  label="Dismiss"
                  size="icon-sm"
                  disabled={dismissing !== null}
                  onClick={() => void dismiss(work.id)}
                >
                  <X aria-hidden="true" />
                </IconButton>
              </div>
            )}
          </div>
        </div>
      )}
    </>
  );
}

function useAgentChat(id: string) {
  const chat = useChat(id);
  const { show } = useStatusLine();
  const reportFailure = useEffectEvent((message: string) =>
    show({
      tone: "error",
      message,
      action: { label: "Retry", run: chat.retry },
    }),
  );
  useEffect(() => {
    if (chat.error) return reportFailure(chat.error.sentence);
  }, [chat.error]);
  return chat.snapshot;
}

/** What a Chat's running step does, and since when. */
function chatDoing(snapshot: ReturnType<typeof useAgentChat>) {
  const step = snapshot?.items
    .flatMap((item) => (item.kind === "steps" && !item.owner ? item.steps : []))
    .reverse()
    .find((step) => step.state === "running");
  return {
    detail: step
      ? stepWords(step)
          .parts.map((part) => part.text)
          .filter(Boolean)
          .join(" ")
      : snapshot?.chat.doing?.label,
    started: step?.started_at ?? snapshot?.chat.doing?.since,
  };
}

/** The same, as words for a card of the Chat with this ID. */
export function ChatDoing({
  chatId,
  fallback,
  since,
}: {
  chatId: string;
  fallback?: string;
  /** When the work began, for a Chat that has reported no time of its own. */
  since?: string;
}) {
  const doing = chatDoing(useAgentChat(chatId));
  const started = doing.started ?? since;
  return (
    <>
      {doing.detail ?? fallback}
      {started && <Elapsed started={started} />}
    </>
  );
}

/** A linked Chat can be working before the host has an agent record for it. */
function WorkingChat({
  chat,
  compact = false,
}: {
  chat: ChatSummary;
  compact?: boolean;
}) {
  const snapshot = useAgentChat(chat.id);
  const { detail: doing, started } = chatDoing(snapshot);
  const detail = doing ?? chat.status.detail;
  if (compact) {
    return (
      <>
        <span className="ticket-review-ribbon-who">
          {agentName(chat)}
          <span className={detail ? "sr-only" : undefined}>
            {" "}
            is working on this ticket
          </span>
        </span>
        {(detail || started) && (
          <span className="ticket-review-ribbon-detail">
            {detail && (
              <>
                <span aria-hidden="true">· </span>
                {detail}
              </>
            )}
            {started && <Elapsed started={started} />}
          </span>
        )}
      </>
    );
  }
  return (
    <>
      <div className="ticket-decision-line ticket-decision-title">
        <HarnessMark
          harness={chat.harness_id}
          name={chat.harness_name}
          decorative
        />
        <span>{agentName(chat)} is working on this ticket</span>
      </div>
      {(detail || started) && (
        <p className="ticket-decision-byline">
          {detail}
          {started && <Elapsed started={started} />}
        </p>
      )}
    </>
  );
}

type PendingRequest = Extract<TranscriptItem, { kind: "request" }>;

function approvalTitle(request: PendingRequest | undefined, name: string) {
  if (!request || request.command || request.title.endsWith("wants to run"))
    return `${name} wants to run`;
  return request.owner ? `${name} ${request.title}` : request.title;
}

function AgentRequest({
  state,
  actions,
}: {
  state: Extract<TicketAgentState, { kind: "request" }>;
  actions: React.ReactNode;
}) {
  const snapshot = useAgentChat(state.target.chatId);
  const requestId =
    state.request === "approval"
      ? state.agent?.approval?.id
      : state.agent?.question?.id;
  const request = snapshot?.items.find(
    (item): item is PendingRequest =>
      item.kind === "request" &&
      item.state === "pending" &&
      !item.connector_approval &&
      item.request === state.request &&
      (!requestId || item.id === requestId) &&
      (!state.agent ||
        (item.owner ?? null) === (state.agent.sub_agent ?? null)),
  );
  const asker =
    state.agent ??
    snapshot?.chat.sub_agents.find((agent) => agent.id === request?.owner) ??
    state.chat;
  const name =
    asker && "harness_name" in asker
      ? agentName(asker)
      : (asker?.model ?? snapshot?.chat.harness.name ?? "An agent");
  const approval = state.request === "approval";
  const command =
    request?.command ?? request?.subject ?? state.agent?.approval?.summary;
  const folder =
    request?.folder ?? snapshot?.chat.folder.path ?? state.chat?.folder_name;
  const title = approval
    ? approvalTitle(request, name)
    : (request?.subject ??
      request?.title ??
      state.agent?.question?.summary ??
      "A question from an agent");
  const announcement = (
    <div role="alert" className="ticket-agent-content">
      <p className="ticket-decision-line ticket-decision-title">
        <StatusDot tone="attention" size={6} />
        {title}
      </p>
      {approval && command && (
        <code className="ticket-agent-command chat-mono">{command}</code>
      )}
      {approval && (folder || request?.at) && (
        <p className="ticket-decision-byline">
          <span>
            {folder}
            {folder && request?.at && " · "}
            {request?.at && (
              <>
                asked <Time value={request.at} />
              </>
            )}
          </span>
        </p>
      )}
    </div>
  );
  return approval && request ? (
    <ApprovalChoices
      key={request.id}
      request={request}
      chatId={state.target.chatId}
      announcement={announcement}
    >
      {actions}
    </ApprovalChoices>
  ) : (
    <>
      <div className="ticket-decision-sheet">{announcement}</div>
      <div className="ticket-decision-lip">
        <div className="ticket-decision-row">{actions}</div>
      </div>
    </>
  );
}

function ApprovalChoices({
  request,
  chatId,
  announcement,
  children,
}: {
  request: PendingRequest;
  chatId: string;
  announcement: React.ReactNode;
  children: React.ReactNode;
}) {
  const client = useChatClient();
  const reportUnknownAnswer = useContext(AgentContext)?.reportUnknownAnswer;
  const choiceId = useId();
  const inFlight = useRef(false);
  const [picked, setPicked] = useState<string | null>(null);
  const [failure, setFailure] = useState<"refused" | "contact_lost" | null>(
    null,
  );
  const deliveryUnknown = failure === "contact_lost";
  const pick = (optionId: string) => {
    if (inFlight.current) return;
    inFlight.current = true;
    setPicked(optionId);
    setFailure(null);
    void client
      .answer(chatId, request.id, { option_id: optionId })
      .catch((reason: unknown) => {
        if (reason instanceof ChatError && reason.code === "contact_lost") {
          setFailure("contact_lost");
          reportUnknownAnswer?.();
          return;
        }
        inFlight.current = false;
        setPicked(null);
        setFailure("refused");
      });
  };
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (
      event.defaultPrevented ||
      event.nativeEvent.isComposing ||
      event.repeat ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey ||
      event.shiftKey ||
      !/^[1-3]$/.test(event.key) ||
      !event.currentTarget.contains(document.activeElement)
    )
      return;
    const option = request.options[Number(event.key) - 1];
    if (!option) return;
    event.preventDefault();
    event.stopPropagation();
    if (inFlight.current) return;
    event.currentTarget
      .querySelector<HTMLButtonElement>(
        `button[aria-keyshortcuts="${event.key}"]`,
      )
      ?.focus();
    pick(option.id);
  };
  return (
    <div className="ticket-agent-content" onKeyDown={onKey}>
      <div className="ticket-decision-sheet">
        {announcement}
        {failure === "refused" && (
          <p role="status" className="ticket-decision-byline">
            Answer not sent · Pick again to retry
          </p>
        )}
      </div>
      <div className="ticket-decision-lip">
        <div className="ticket-decision-row ticket-approval-choices">
          {request.options.map((option, index) => {
            const warningId = option.warning
              ? `${choiceId}-${index}`
              : undefined;
            return (
              <div
                className="grid min-w-0 justify-items-start gap-1"
                key={option.id}
              >
                <Button
                  type="button"
                  size="compact"
                  variant={index === 0 ? "default" : "outline"}
                  disabled={
                    deliveryUnknown || (picked !== null && picked !== option.id)
                  }
                  busy={!deliveryUnknown && picked === option.id}
                  onClick={() => pick(option.id)}
                  aria-keyshortcuts={index < 3 ? String(index + 1) : undefined}
                  aria-describedby={warningId}
                >
                  {option.label === "Allow for this session"
                    ? "Allow in this Chat"
                    : option.label}
                  {index < 3 && <Kbd aria-hidden="true">{index + 1}</Kbd>}
                </Button>
                {option.warning && (
                  <p
                    id={warningId}
                    className="ticket-decision-byline max-w-40 whitespace-pre-wrap wrap-anywhere"
                  >
                    {option.warning}
                  </p>
                )}
              </div>
            );
          })}
          {children}
        </div>
      </div>
    </div>
  );
}
