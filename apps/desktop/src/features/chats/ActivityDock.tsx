import { useAgentProfile } from "@/features/chats/agent-chat-context";
import {
  useCanSendQueued,
  useAskedAgent,
} from "@/features/chats/recipient-context";
import { cn } from "cn";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  Fragment,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
  type Ref,
} from "react";
import {
  ArrowDown,
  ArrowUp,
  Check,
  ChevronLeft,
  ChevronRight,
  CornerDownRight,
  CornerUpRight,
  LoaderCircle,
  MessageCircleQuestionMark,
  Paperclip,
  Pencil,
  TriangleAlert,
  X,
} from "@/lib/icons";
import { Presence } from "@/components/ui/motion";
import { Rise, Space } from "@/features/chats/arrivals";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { Count } from "@/components/ui/count";
import { QueuedRows } from "@/features/chats/chat-menus";
import { CopyButton } from "@/components/ui/copy-button";
import { Time } from "@/components/ui/time";
import { Disclosure } from "@/components/ui/disclosure";
import { Tooltip } from "@/components/ui/tooltip";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import { StatusDot } from "@/components/ui/status-dot";
import type {
  ChatState,
  RequestAnswer,
  SubAgent,
} from "@/features/chats/client";
import { RecordLink } from "@/components/ui/record-link";
import type {
  AnswerDraft,
  QuestionDrafts,
} from "@/features/chats/question-drafts";
import { requestChoices as choices } from "@/features/chats/dock-focus";
import { QuestionParts } from "@/features/chats/QuestionParts";
import { answeredCount } from "@/features/chats/question-parts";
import {
  approvalTitleParts,
  askerOf,
  isDenyOption,
  recordNamer,
  requestAskerTitle,
  requestTargetKey,
  shownRequestIndex,
  type RequestSelection,
  requestLabel,
  ticketdParts,
  type PendingRequest,
  type RecordName,
} from "@/features/chats/model";

type Queued = ChatState["queue"][number];

type RequestFocus = boolean | number | (() => boolean);
export type RequestFocusTarget = {
  id: string;
  n?: number | undefined;
} | null;
type ApprovalHeading = { label: string; actions: ReactNode };

type IndexedOption = {
  option: PendingRequest["options"][number];
  index: number;
};

/**
 * How a request names the sub-agent that asks. `open` makes the name a link to
 * its view (in the Chat); without it the name is plain text (in its own view).
 */
export type RequestAsker = {
  agents: readonly SubAgent[];
  open?: (agent: SubAgent, opener: string) => void;
};

/** The sub-agent can open its view directly from an approval heading. */
function ApprovalTitle({
  request,
  asker,
}: {
  request: PendingRequest;
  asker: RequestAsker | undefined;
}) {
  const agent = asker && askerOf(request, asker.agents);
  const [name, title] = approvalTitleParts(
    request.title,
    requestAskerTitle(request, asker?.agents ?? []),
  );
  return (
    <>
      {name &&
        (agent && asker?.open ? (
          <RecordLink
            data-sub-agent={`request:${request.id}`}
            title={name === agent.title ? undefined : agent.title}
            onClick={() => asker.open?.(agent, `request:${request.id}`)}
          >
            {name}
          </RecordLink>
        ) : (
          <span>{name}</span>
        ))}
      {name && title && " "}
      {title}
    </>
  );
}

function CommandWell({
  text,
  id,
  copy = true,
}: {
  text: string;
  id?: string;
  copy?: boolean;
}) {
  const box = useRef<HTMLPreElement>(null);
  const [open, setOpen] = useState(false);
  // Only a command that its box cuts off offers the rest.
  const [cut, setCut] = useState(false);
  useLayoutEffect(() => {
    const out = box.current;
    if (!out || open) return;
    const measure = () => setCut(out.scrollHeight > out.clientHeight + 1);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(out);
    return () => observer.disconnect();
  }, [text, open]);
  const lines = text.split("\n").length;
  return (
    <>
      <div className="chat-approval-command" data-open={open ? "" : undefined}>
        <pre
          ref={box}
          className="chat-out"
          role="region"
          aria-label="Command text"
          tabIndex={0}
        >
          <code id={id}>{text}</code>
        </pre>
        {copy && (
          <div className="chat-approval-copy">
            <CopyButton size="icon-compact" text={text} label="Copy command" />
          </div>
        )}
      </div>
      {(cut || open) && (
        <button
          type="button"
          className="chat-command-more"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          {open
            ? "Show less"
            : lines > 1
              ? `Show all ${lines} lines`
              : "Show the whole command"}
        </button>
      )}
    </>
  );
}

function Request({
  request,
  position,
  count,
  onStep,
  restorePagerFocus = null,
  onPagerFocusRestored,
  onAnswer,
  onLeave,
  onAnswered,
  name,
  asker,
  answerInComposer,
  answerDraft,
  questionDrafts,
  focusTitle = false,
  approvalHeading,
}: {
  request: PendingRequest;
  /** Names the Chat's linked records by their titles. */
  name: RecordName;
  asker?: RequestAsker;
  position: number;
  count: number;
  onStep?: (direction: "prev" | "next", byKeyboard: boolean) => void;
  restorePagerFocus?: "prev" | "next" | null;
  onPagerFocusRestored?: (requestId: string) => void;
  /** Take focus on the title when shown. */
  focusTitle?: RequestFocus;
  /** In a sub-agent, the approval shares the compact footer status row. */
  approvalHeading?: ApprovalHeading;
  onAnswer: (answer: RequestAnswer) => Promise<void | false>;
  answerInComposer: boolean;
  answerDraft?: AnswerDraft | undefined;
  questionDrafts: QuestionDrafts;
  /** Successful answers can return to the view that opened the Chat. */
  onAnswered?: (requestId: string, origin: Element | null) => void;
  /** ↓ from the last choice, Esc, or an answer: focus goes back to the message box. */
  onLeave: () => void;
}) {
  const titleId = useId();
  const reasonId = useId();
  const commandId = useId();
  const subjectId = useId();
  const title = useRef<HTMLHeadingElement>(null);
  const prevButton = useRef<HTMLButtonElement>(null);
  const nextButton = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const heading = title.current;
    if (
      heading &&
      (typeof focusTitle === "function" ? focusTitle() : focusTitle)
    )
      heading.focus();
  }, [focusTitle]);
  useLayoutEffect(() => {
    if (!restorePagerFocus) return;
    if (
      document.activeElement === document.body ||
      document.activeElement === null
    ) {
      const button =
        restorePagerFocus === "prev" ? prevButton.current : nextButton.current;
      button?.focus({ preventScroll: true });
    }
    onPagerFocusRestored?.(request.id);
  }, [restorePagerFocus, onPagerFocusRestored, request.id]);
  const sending = answerDraft?.pending ?? null;
  const text = answerDraft?.text ?? "";
  const [error, setError] = useState<FailureDescription | null>(null);
  const [showCommand, setShowCommand] = useState(false);
  const question = request.request === "question";
  const compactApproval = question ? undefined : approvalHeading;
  const showAnswerField = question && request.free_text && !answerInComposer;
  const structured = !!request.ticketd?.length;
  const command =
    !question && (!structured || compactApproval)
      ? request.command || (!structured ? request.subject : undefined)
      : undefined;
  const subject =
    command && request.subject !== command ? request.subject : undefined;
  const exact = command
    ? undefined
    : (request.command ?? (structured ? request.subject : undefined));
  const parts = question ? request.parts : undefined;
  const answeredParts = parts
    ? answeredCount(parts, answerDraft?.parts)
    : undefined;
  const submit = (answer: RequestAnswer) => {
    if (!questionDrafts.begin(request.id, answer, answerInComposer)) return;
    const origin = document.activeElement;
    setError(null);
    onAnswer(answer).then(
      (result) => {
        if (result === false) {
          questionDrafts.settle(request.id, answer, false);
          return;
        }
        // The main Chat closes the draft when the request leaves pending,
        // including when live state projects it as expired before a receipt.
        if (onAnswered) {
          onAnswered(request.id, origin);
          return;
        }
        questionDrafts.settle(request.id, answer, true);
        if (
          document.activeElement === origin ||
          document.activeElement === document.body
        )
          onLeave();
      },
      (reason: unknown) => {
        questionDrafts.settle(request.id, answer, false);
        const failure = describeFailure(reason, "send your answer");
        // Picking again is the retry.
        setError({
          ...failure,
          sentence:
            question && "option_id" in answer
              ? `${failure.sentence} Pick again to retry.`
              : failure.sentence,
        });
      },
    );
  };
  const pick = (option_id: string) => submit({ option_id });
  const selected = sending && "option_id" in sending ? sending.option_id : null;
  const commandDisclosure = exact ? (
    <div className="chat-request-command">
      <Disclosure
        label="Command"
        variant="caption"
        open={showCommand}
        onOpenChange={setShowCommand}
      >
        {showCommand && <CommandWell text={exact} />}
      </Disclosure>
    </div>
  ) : null;
  const indexedOptions: IndexedOption[] = request.options.map(
    (option, index) => ({ option, index }),
  );
  const leading = {
    slot: "leading",
    options: indexedOptions.filter(({ option }) => isDenyOption(option)),
  };
  const trailing = {
    slot: "trailing",
    options: indexedOptions.filter(({ option }) => !isDenyOption(option)),
  };
  const footerGroups =
    leading.options[0]?.index === 0 ? [leading, trailing] : [trailing, leading];
  const useChoiceRows =
    question ||
    indexedOptions.length > 3 ||
    indexedOptions.some(({ option }) => option.warning || option.description) ||
    // Interleaved choices use rows so the reading order follows the request.
    footerGroups
      .flatMap(({ options }) => options)
      .some(({ index }, position) => index !== position);
  const renderApprovalChoice = (
    { option, index }: IndexedOption,
    role: "deny" | "secondary" | "primary",
  ) => (
    <Button
      key={option.id}
      type="button"
      variant={
        role === "deny"
          ? "ghost-destructive"
          : role === "primary"
            ? "default"
            : "outline"
      }
      size="compact"
      data-choice={index}
      data-approval-primary={role === "primary" ? "" : undefined}
      busy={sending !== null}
      aria-keyshortcuts={String(index + 1)}
      onClick={() => pick(option.id)}
    >
      {role === "deny" ? (
        <X aria-hidden />
      ) : (
        <Check
          className={cn(role === "secondary" && "text-icon-positive")}
          aria-hidden
        />
      )}
      {option.label}
      <ButtonKeyHint>
        {selected === option.id ? (
          <LoaderCircle size={12} className="chat-spin" />
        ) : (
          index + 1
        )}
      </ButtonKeyHint>
    </Button>
  );
  const choiceRows = (
    <div className="chat-request-options">
      {indexedOptions.map(({ option, index }) => {
        const descriptionId = `${titleId}-option-description-${index}`;
        const described = option.description || option.warning;
        return (
          <button
            key={option.id}
            type="button"
            data-choice={index}
            className="chat-option"
            aria-disabled={sending !== null || undefined}
            data-selected={selected === option.id ? "" : undefined}
            aria-pressed={question ? selected === option.id : undefined}
            aria-describedby={described ? descriptionId : undefined}
            aria-keyshortcuts={index < 9 ? String(index + 1) : undefined}
            onClick={() => pick(option.id)}
          >
            {!question && isDenyOption(option) && (
              <X className="chat-option-deny" aria-hidden />
            )}
            <span>{option.label}</span>
            {selected === option.id && (
              <LoaderCircle size={12} className="chat-spin" aria-hidden />
            )}
            {described && (
              <small id={descriptionId} aria-hidden="true">
                {option.description}
                {option.description && option.warning && <br />}
                {option.warning && (
                  <span className="chat-option-warning">
                    <TriangleAlert aria-hidden />
                    <span>{option.warning}</span>
                  </span>
                )}
              </small>
            )}
          </button>
        );
      })}
    </div>
  );
  const titleContent = question ? (
    requestLabel(request)
  ) : (
    <>
      <ApprovalTitle request={request} asker={asker} />
      {request.ticketd?.length ? (
        <>
          {" "}
          {ticketdParts(request.ticketd, 2, name, true).map((part, index) => (
            <Fragment key={index}>
              {index > 0 && part.text !== "," && " "}
              {part.code ? (
                <code className="chat-mono">{part.text}</code>
              ) : (
                part.text
              )}
            </Fragment>
          ))}
        </>
      ) : null}
    </>
  );
  const header = (
    <div
      className={cn(
        "chat-request-head",
        compactApproval && "chat-subagent-foot",
      )}
    >
      {question ? (
        <MessageCircleQuestionMark size={16} aria-hidden />
      ) : compactApproval ? (
        <StatusDot tone="attention" size={6} />
      ) : (
        <StatusDot tone="attention" />
      )}
      {/* Focusable so a notification can bring the person straight to it. */}
      <h3
        ref={title}
        id={titleId}
        className="chat-request-title"
        tabIndex={-1}
        aria-describedby={command ? commandId : undefined}
      >
        {compactApproval ? (
          <>
            <span aria-hidden>{compactApproval.label}</span>
            <span className="sr-only">{titleContent}</span>
          </>
        ) : (
          titleContent
        )}
      </h3>
      {!question && (
        <span className="chat-request-age shrink-0">
          Asked{" "}
          <Time
            value={request.at}
            format={compactApproval ? "compact" : "sentence"}
          />
        </span>
      )}
      {parts && parts.length > 1 && (
        <span className="chat-request-age shrink-0">
          {answeredParts} of {parts.length} answered
        </span>
      )}
      {count > 1 && (
        <span className="chat-request-pager">
          <span className="chat-request-count">
            {position} of {count}
          </span>
          {onStep && (
            <>
              <IconButton
                ref={prevButton}
                type="button"
                variant="ghost"
                size="icon-card"
                label="Previous request"
                onMouseDown={(event) => event.preventDefault()}
                onClick={(event) => onStep("prev", event.detail === 0)}
              >
                <ChevronLeft aria-hidden />
              </IconButton>
              <IconButton
                ref={nextButton}
                type="button"
                variant="ghost"
                size="icon-card"
                label="Next request"
                onMouseDown={(event) => event.preventDefault()}
                onClick={(event) => onStep("next", event.detail === 0)}
              >
                <ChevronRight aria-hidden />
              </IconButton>
            </>
          )}
        </span>
      )}
      {compactApproval?.actions}
    </div>
  );
  return (
    <Rise
      role="group"
      data-request={request.request}
      data-parts={parts ? "" : undefined}
      data-compact-approval={compactApproval ? "" : undefined}
      aria-labelledby={
        command && request.subject
          ? `${titleId} ${subject ? subjectId : commandId}`
          : titleId
      }
      {...(request.reason &&
        (question || !error) && { "aria-describedby": reasonId })}
      onKeyDown={(event) => {
        // Portaled Details owns its keys and returns focus to its own trigger.
        if (!event.currentTarget.contains(event.target as Node)) return;
        // Esc inside a request goes back to the message box (CH-54).
        if (event.key === "Escape" && !event.nativeEvent.isComposing) {
          event.preventDefault();
          onLeave();
          return;
        }
        const list = choices(event.currentTarget);
        // A question in parts moves through its own rows; from its title the
        // keys still reach the open part.
        if (parts) {
          const digit = /^[1-9]$/.test(event.key);
          const choice =
            list[
              digit ? Number(event.key) - 1 : event.key === "ArrowDown" ? 0 : -1
            ];
          if (event.target !== title.current || !choice) return;
          event.preventDefault();
          choice.focus();
          if (digit) choice.click();
          return;
        }
        const at = list.indexOf(event.target as HTMLButtonElement);
        // Opening an approval from Inbox or a notification focuses its title
        // so the request is announced before the person chooses an answer.
        if (
          (at < 0 && event.target !== title.current) ||
          event.altKey ||
          event.metaKey ||
          event.ctrlKey ||
          event.nativeEvent.isComposing
        )
          return;
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          event.preventDefault();
          const next = at + (event.key === "ArrowDown" ? 1 : -1);
          if (next >= list.length) onLeave();
          else list[Math.max(0, next)]?.focus();
        } else if (/^[1-9]$/.test(event.key)) {
          const option = request.options[Number(event.key) - 1];
          if (!option) return;
          event.preventDefault();
          pick(option.id);
        }
      }}
    >
      {parts ? (
        <>
          {header}
          {request.reason && (
            <p id={reasonId} className="chat-request-reason chat-parts-reason">
              <CodeSpans text={request.reason} />
            </p>
          )}
          <QuestionParts
            parts={parts}
            draft={answerDraft?.parts}
            sending={sending !== null}
            onDraft={(next) => questionDrafts.setParts(request.id, next)}
            onSend={(answers) => submit({ answers })}
            onLeave={onLeave}
          />
          {error && <FailureAlert size="compact" failure={error} />}
        </>
      ) : question ? (
        <>
          {header}
          <div className="chat-request-body">
            {request.reason && (
              <p id={reasonId} className="chat-request-reason">
                <CodeSpans text={request.reason} />
              </p>
            )}
            {commandDisclosure}
            {choiceRows}
            {showAnswerField && (
              <form
                className="flex items-center gap-2"
                onSubmit={(event) => {
                  event.preventDefault();
                  if (text.trim()) submit({ text: text.trim() });
                }}
              >
                <Input
                  aria-label="Answer"
                  placeholder="Type your answer"
                  value={text}
                  readOnly={sending !== null}
                  onChange={(event) =>
                    questionDrafts.setText(request.id, event.target.value)
                  }
                />
                <Button
                  type="submit"
                  size="compact"
                  disabled={!text.trim() || sending !== null}
                >
                  Send answer
                </Button>
              </form>
            )}
            {error && <FailureAlert size="compact" failure={error} />}
          </div>
        </>
      ) : (
        <>
          {compactApproval && header}
          <div className="chat-approval-content">
            {!compactApproval && header}
            <div className="chat-request-body">
              {compactApproval && (structured || !request.command) && (
                <p className="chat-request-reason">{titleContent}</p>
              )}
              {subject && (
                <p id={subjectId} className="chat-request-reason">
                  <CodeSpans text={subject} />
                </p>
              )}
              {error ? (
                <div className="chat-approval-feedback">
                  <FailureState
                    size="inline"
                    label="Answer not sent"
                    detailsVariant="popover"
                    failure={error}
                    actions={<span>Pick again to retry.</span>}
                  />
                </div>
              ) : (
                request.reason && (
                  <p id={reasonId} className="chat-request-reason">
                    <CodeSpans text={request.reason} />
                  </p>
                )
              )}
              {command && (
                <CommandWell
                  id={commandId}
                  text={command}
                  copy={Boolean(request.command)}
                />
              )}
              {commandDisclosure}
              {request.folder && (
                <p className="chat-request-reason wrap-anywhere">
                  <span>Working folder</span>{" "}
                  <code className="chat-mono">{request.folder}</code>
                </p>
              )}
              {useChoiceRows && choiceRows}
            </div>
          </div>
          {indexedOptions.length > 0 && !useChoiceRows && (
            <div className="chat-request-footer" data-slot="approval-footer">
              {footerGroups.map(
                ({ slot, options }) =>
                  options.length > 0 && (
                    <div key={slot} className={`ui-footer-${slot}`}>
                      {options.map((item, index) =>
                        renderApprovalChoice(
                          item,
                          slot === "leading"
                            ? "deny"
                            : index === 0
                              ? "primary"
                              : "secondary",
                        ),
                      )}
                    </div>
                  ),
              )}
            </div>
          )}
        </>
      )}
    </Rise>
  );
}

/** Who a queued message is for, by the handle once the profile is read. */
function AgentNote({ agent }: { agent: { id: string; name: string } }) {
  const { handle } = useAgentProfile(agent);
  return (
    <span className="chat-queue-note">
      {handle ? `@${handle}` : `To ${agent.name}`}
    </span>
  );
}

function QueueCard({
  queued,
  canSendNow,
  steerEffect,
  adopted,
  canRemove,
  move,
  onSendNow,
  onEdit,
  onRemove,
}: {
  queued: Queued;
  canSendNow: boolean;
  /** Set while a turn runs: Send now steers it, and this says what that does. */
  steerEffect?: string | undefined;
  adopted: boolean;
  canRemove: boolean;
  move?: { up: boolean; down: boolean; run: (by: -1 | 1) => void } | undefined;
  onSendNow: () => Promise<void>;
  onEdit: () => void;
  onRemove: () => void;
}) {
  const textId = useId();
  const asked = useAskedAgent(queued.id);
  const row = useRef<HTMLDivElement>(null);
  const reorder = (by: -1 | 1) => {
    // The move button can become disabled at either end of the queue.
    row.current?.focus({ preventScroll: true });
    move?.run(by);
  };
  const [sending, setSending] = useState(false);
  const sendNow = () => {
    setSending(true);
    // On success the card leaves the queue; on failure it stays.
    onSendNow().catch(() => setSending(false));
  };
  const filesId = useId();
  const fileCount = queued.attachments?.length ?? 0;
  const fileNames = (queued.attachments ?? [])
    .map((file) => file.name)
    .join(", ");
  return (
    // Its own space closes with its fade, so the cards below glide up.
    <Space as="li" className="chat-queue-card">
      <ContextMenuTarget
        label="Queued message actions"
        disabled={sending}
        menu={() => (
          <QueuedRows
            canSendNow={canSendNow}
            sendLabel={steerEffect === undefined ? "Send now" : "Steer now"}
            canEdit={!adopted}
            canRemove={canRemove}
            move={move && { up: move.up, down: move.down, run: reorder }}
            onSendNow={sendNow}
            onEdit={onEdit}
            onRemove={onRemove}
          />
        )}
      >
        <Rise
          ref={row}
          className="flex min-h-8 w-full items-center"
          role="group"
          aria-labelledby={textId}
          aria-describedby={fileCount ? filesId : undefined}
          tabIndex={0}
        >
          <span className="chat-queue-main">
            {asked && <AgentNote agent={asked} />}
            <span id={textId} className="chat-queue-text">
              {queued.text || fileNames}
            </span>
            {queued.editing && <span className="chat-queue-note">Editing</span>}
            {!queued.editing && queued.refused_steer && (
              <span className="chat-queue-note">
                Couldn't steer; queued · {queued.refused_steer}
              </span>
            )}
          </span>
          {fileCount > 0 && (
            <span id={filesId} hidden>
              {`${fileCount === 1 ? "1 file" : `${fileCount} files`}: ${fileNames}`}
            </span>
          )}
          {Boolean(queued.attachments?.length) && (
            <Tooltip content={fileNames}>
              <span
                className="chat-queue-files"
                role="img"
                aria-label={fileCount === 1 ? "1 file" : `${fileCount} files`}
              >
                <Paperclip size={14} aria-hidden />
                <span aria-hidden>{queued.attachments?.length}</span>
              </span>
            </Tooltip>
          )}
          {sending ? (
            <span className="chat-queue-sending">Sending…</span>
          ) : (
            <span className="chat-queue-actions">
              {move && (
                <>
                  <IconButton
                    type="button"
                    label="Move queued message up"
                    size="icon-row-action"
                    aria-describedby={textId}
                    disabled={!move.up}
                    onClick={() => reorder(-1)}
                  >
                    <ArrowUp aria-hidden />
                  </IconButton>
                  <IconButton
                    type="button"
                    label="Move queued message down"
                    size="icon-row-action"
                    aria-describedby={textId}
                    disabled={!move.down}
                    onClick={() => reorder(1)}
                  >
                    <ArrowDown aria-hidden />
                  </IconButton>
                </>
              )}
              {canSendNow && (
                <IconButton
                  type="button"
                  label={steerEffect === undefined ? "Send now" : "Steer"}
                  size="icon-row-action"
                  {...(steerEffect && {
                    tooltipLabel: `Steer now: ${steerEffect}`,
                  })}
                  aria-describedby={textId}
                  onClick={() => {
                    setSending(true);
                    // On success the card leaves the queue; on failure it stays.
                    onSendNow().catch(() => setSending(false));
                  }}
                >
                  <CornerUpRight aria-hidden />
                </IconButton>
              )}
              {!adopted && (
                <IconButton
                  type="button"
                  label="Edit in the message box"
                  size="icon-row-action"
                  aria-describedby={textId}
                  onClick={onEdit}
                >
                  <Pencil aria-hidden />
                </IconButton>
              )}
              <IconButton
                type="button"
                label="Remove from queue"
                size="icon-row-action"
                disabled={!canRemove}
                aria-describedby={textId}
                onClick={onRemove}
              >
                <X aria-hidden />
              </IconButton>
            </span>
          )}
        </Rise>
      </ContextMenuTarget>
    </Space>
  );
}

/**
 * Everything that needs the person, seated on the composer: the pending
 * request, the plan pill (#367), then the queue. Not drawn when there is
 * nothing to show. A request never takes focus from the message box.
 */
export function ActivityDock({
  chat,
  requests,
  plan,
  strip,
  tasks,
  lead,
  asker,
  dockRef,
  onAnswer,
  composerQuestion,
  answerDraft,
  answerDrafts,
  questionDrafts,
  onLeave,
  onAnswered,
  onSendNow,
  queueEdits,
  draftLocked,
  onEdit,
  onRemove,
  onReorder,
  onResume,
  showQueue = true,
  focusTarget = null,
  focusFirst = false,
  approvalHeading,
  selection: shownSelection,
}: {
  chat: ChatState;
  /** Held by a caller that also needs to know which card shows. */
  selection?: [RequestSelection, (next: RequestSelection) => void];
  /** Targets a specific pending request to select and focus its title once. */
  focusTarget?: RequestFocusTarget;
  /** Focuses the fallback first request title when no paged request is selected. */
  focusFirst?: RequestFocus;
  approvalHeading?: ApprovalHeading;
  /** Pending requests in display order; the first one is shown. */
  requests: PendingRequest[];
  /** The plan pill, when the turn has a plan. */
  plan?: ReactNode;
  /** The sub-agent strip, beside the plan pill on one line. */
  strip?: ReactNode;
  /** The background-task pill, beside the others on one line. */
  tasks?: ReactNode;
  /** Above everything else in the dock: a line saying another agent needs the person. */
  lead?: ReactNode;
  /** Names the sub-agent a request is for, in its title; absent: the host's words stand. */
  asker?: RequestAsker;
  dockRef?: Ref<HTMLDivElement>;
  /** Returns false when the caller already reported a refused answer. */
  onAnswer: (requestId: string, answer: RequestAnswer) => Promise<void | false>;
  composerQuestion?: string | undefined;
  answerDraft?: AnswerDraft | undefined;
  answerDrafts?: ReadonlyMap<string, AnswerDraft> | undefined;
  questionDrafts: QuestionDrafts;
  onLeave: () => void;
  onAnswered?: (requestId: string, origin: Element | null) => void;
  showQueue?: boolean;
  onSendNow?: (queuedId: string) => Promise<void>;
  queueEdits?: readonly string[];
  draftLocked?: boolean;
  onEdit?: (queuedId: string) => void;
  onRemove?: (queuedId: string) => void;
  onReorder?: (expected: string[], order: string[]) => Promise<unknown>;
  onResume?: () => void;
}) {
  const ownSelection = useState<RequestSelection>({
    selectedId: null,
    targetKey: null,
  });
  const [selection, setSelection] = shownSelection ?? ownSelection;
  const [pagerFocus, setPagerFocus] = useState<{
    id: string;
    dir: "prev" | "next";
  } | null>(null);
  const targetKey = requestTargetKey(focusTarget);
  const matchingTarget = focusTarget
    ? requests.find((item) => item.id === focusTarget.id)
    : undefined;
  const targetActive =
    Boolean(matchingTarget) && selection.targetKey !== targetKey;
  const selectedIndex = requests.findIndex(
    (item) =>
      item.id === (targetActive ? matchingTarget?.id : selection.selectedId),
  );
  const activeIndex = shownRequestIndex(requests, selection, focusTarget);
  const request = requests[activeIndex];
  const stepRequest = (direction: "prev" | "next", byKeyboard: boolean) => {
    if (requests.length < 2) return;
    const delta = direction === "next" ? 1 : -1;
    const nextIndex = (activeIndex + delta + requests.length) % requests.length;
    const next = requests[nextIndex];
    if (!next) return;
    setPagerFocus(byKeyboard ? { id: next.id, dir: direction } : null);
    setSelection({ selectedId: next.id, targetKey });
  };
  const clearPagerFocus = useCallback((id: string) => {
    setPagerFocus((current) => (current?.id === id ? null : current));
  }, []);
  const focusTitle: RequestFocus = targetActive
    ? matchingTarget && focusTarget?.n !== undefined
      ? focusTarget.n
      : true
    : pagerFocus || selectedIndex >= 0
      ? false
      : focusFirst;
  const activeDraft = request
    ? (answerDrafts?.get(request.id) ?? answerDraft)
    : undefined;
  const announcement =
    requests.length > 1 && request
      ? `${activeIndex + 1} of ${requests.length}: ${requestLabel(
          request,
          undefined,
          asker ? requestAskerTitle(request, asker.agents) : undefined,
        )}`
      : "";
  // Always drawn (empty it takes no room): a request or the queue that leaves
  // fades out here while the tray closes its space (DockSlot).
  return (
    <div ref={dockRef} className="chat-activity">
      <div className="sr-only" aria-live="polite">
        {announcement}
      </div>
      {lead}
      {/* One request at a time: the next waits for the answered one to leave. */}
      <Presence initial={false} mode="wait">
        {request && (
          <Request
            key={request.id}
            request={request}
            position={activeIndex + 1}
            count={requests.length}
            onStep={stepRequest}
            restorePagerFocus={
              pagerFocus?.id === request.id ? pagerFocus.dir : null
            }
            onPagerFocusRestored={clearPagerFocus}
            onAnswer={(answer) => onAnswer(request.id, answer)}
            answerInComposer={composerQuestion === request.id}
            answerDraft={activeDraft}
            questionDrafts={questionDrafts}
            onLeave={onLeave}
            {...(onAnswered && { onAnswered })}
            name={recordNamer(chat.links)}
            {...(asker && { asker })}
            focusTitle={focusTitle}
            {...(approvalHeading && { approvalHeading })}
          />
        )}
      </Presence>
      {(plan || strip || tasks) && (
        <section
          className="chat-activity-slot"
          data-line={
            [plan, strip, tasks].filter(Boolean).length > 1 ? "" : undefined
          }
        >
          {plan}
          {strip}
          {tasks}
        </section>
      )}
      {showQueue && onSendNow && onEdit && onRemove && onResume && (
        <ChatQueueSection
          chat={chat}
          onSendNow={onSendNow}
          queueEdits={queueEdits ?? []}
          draftLocked={draftLocked ?? false}
          onEdit={onEdit}
          onRemove={onRemove}
          {...(onReorder && { onReorder })}
          onResume={onResume}
        />
      )}
    </div>
  );
}

/** Queued follow-up messages section, embedded inside the composer or dock. */
export function ChatQueueSection({
  chat,
  onSendNow,
  queueEdits,
  draftLocked,
  onEdit,
  onRemove,
  onReorder,
  onResume,
}: {
  chat: ChatState;
  onSendNow: (queuedId: string) => Promise<void>;
  queueEdits: readonly string[];
  draftLocked: boolean;
  onEdit: (queuedId: string) => void;
  onRemove: (queuedId: string) => void;
  onReorder?: (expected: string[], order: string[]) => Promise<unknown>;
  onResume: () => void;
}) {
  const { queue, queue_paused: paused } = chat;
  const canSendNow = useCanSendQueued(chat);
  const [moving, setMoving] = useState(false);
  const canMove = !moving && !draftLocked;
  const reorder = (index: number, by: -1 | 1) => {
    const item = queue[index];
    const other = queue[index + by];
    if (!onReorder || !canMove || !item || !other) return;
    const expected = queue.map(({ id }) => id);
    const order = [...expected];
    order[index] = other.id;
    order[index + by] = item.id;
    setMoving(true);
    void onReorder(expected, order).then(
      () => setMoving(false),
      () => setMoving(false),
    );
  };
  const waiting = queue.filter((queued) => !queued.editing).length;
  // During a turn that cannot be steered, a queued message can only wait.
  const live = chat.activity === "working" || chat.activity === "waiting";
  const single =
    queue.length === 1 &&
    !paused &&
    !queue[0]?.editing &&
    !queue[0]?.refused_steer &&
    !queueEdits.includes(queue[0]?.id ?? "");
  return (
    <Presence initial={false}>
      {queue.length > 0 && (
        <QueueSection key="queue" single={single}>
          <div className="chat-queue-head">
            <CornerDownRight
              size={13}
              className="chat-queue-icon shrink-0"
              aria-hidden="true"
            />
            {single ? (
              <span>Queued</span>
            ) : waiting ? (
              <span>
                Queued <Count>{waiting}</Count> ·{" "}
                {paused ? "Paused" : "After this turn"}
              </span>
            ) : (
              <span>Saved for editing</span>
            )}
            {paused && waiting > 0 && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="ml-auto"
                onClick={onResume}
              >
                Resume
              </Button>
            )}
          </div>
          <ol aria-label="Queued messages">
            <Presence initial={false}>
              {queue.map((queued, index) => (
                <QueueCard
                  key={queued.id}
                  queued={queued}
                  adopted={queueEdits.includes(queued.id)}
                  canRemove={!draftLocked}
                  move={
                    onReorder && queue.length > 1
                      ? {
                          up: canMove && index > 0,
                          down: canMove && index < queue.length - 1,
                          run: (by) => reorder(index, by),
                        }
                      : undefined
                  }
                  canSendNow={canSendNow(queued)}
                  {...(live && {
                    steerEffect: chat.steering.effect ?? "",
                  })}
                  onSendNow={() => onSendNow(queued.id)}
                  onEdit={() => onEdit(queued.id)}
                  onRemove={() => onRemove(queued.id)}
                />
              ))}
            </Presence>
          </ol>
        </QueueSection>
      )}
    </Presence>
  );
}

/** The queue's section: it fades up with its first card and out with its last. */
function QueueSection({
  children,
  single = false,
}: {
  children: ReactNode;
  single?: boolean;
}) {
  return (
    <Space>
      <Rise>
        <section className="chat-queue" data-single={single ? "" : undefined}>
          {children}
        </section>
      </Rise>
    </Space>
  );
}

/** Sets a harness's `code spans` in mono; unbalanced backticks stay as written. */
function CodeSpans({ text }: { text: string }) {
  const parts = text.split("`");
  if (parts.length % 2 === 0) return text;
  return parts.map((part, index) =>
    index % 2 ? (
      <code key={index} className="chat-mono">
        {part}
      </code>
    ) : (
      part
    ),
  );
}
