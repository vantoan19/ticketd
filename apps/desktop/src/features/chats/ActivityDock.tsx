import { cn } from "cn";
import { ConnectorMark } from "@/features/settings/plugins/PluginsPicture";
import {
  ConnectorApprovalDetails,
  ConnectorApprovalWarnings,
} from "./ConnectorApprovalDetails";
import {
  deleteLabel,
  isDeleteApproval,
  requestedAction,
} from "./connector-approval-warnings";
import { useSharedNotes } from "@/features/chats/use-shared-notes";
import { useChatClient } from "@/features/chats/client";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useAgentProfile } from "@/features/chats/agent-chat-context";
import {
  useCanSendQueued,
  useAskedAgent,
} from "@/features/chats/recipient-context";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import {
  Fragment,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useCallback,
  type MouseEvent,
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
  Paperclip,
  Pencil,
  Trash2,
  TriangleAlert,
  X,
} from "@/lib/icons";
import { Presence } from "@/components/ui/motion";
import { Spinner } from "@/components/ui/spinner";
import { Switch } from "@/components/ui/switch";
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
import { WaitingCardHead } from "@/features/chats/WaitingCard";
import { ApprovalActions } from "@/features/chats/ApprovalActions";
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
import {
  moveRequestChoice,
  requestChoiceIndex,
  requestChoices as choices,
  requestModifierHeld,
} from "@/features/chats/dock-focus";
import { KeptPictures } from "@/features/chats/KeptPictures";
import { QuestionParts } from "@/features/chats/QuestionParts";
import { openPart } from "@/features/chats/question-parts";
import {
  approvalTitleParts,
  asksForAccess,
  askerOf,
  cutTitle,
  isDenyOption,
  type IndexedOption,
  recordNamer,
  requestAskerTitle,
  requestTargetKey,
  splitApprovalOptions,
  shownRequestIndex,
  type RequestSelection,
  requestLabel,
  ticketdParts,
  type PendingRequest,
  type RecordName,
} from "@/features/chats/model";
import { useRequestAnswer } from "@/features/chats/use-request-answer";

/** How the choices about a site end that also cover pictures of it. */
const PICTURES = "_pictures";

type Queued = ChatState["queue"][number];

type RequestFocus = boolean | number | (() => boolean);
type PagerDirection = "prev" | "next";
type PagerFocus = { direction: PagerDirection; from: Element | null };
export type RequestFocusTarget = {
  id: string;
  n?: number | undefined;
} | null;

/**
 * How a request names the sub-agent that asks. `open` makes the name a link to
 * its view (in the Chat); without it the name is plain text (in its own view).
 */
export type RequestAsker = {
  agents: readonly SubAgent[];
  open?: (agent: SubAgent, opener: string) => void;
};

/** The sub-agent can open its view directly from the request. */
function RequestAskerName({
  request,
  asker,
  name,
}: {
  request: PendingRequest;
  asker: RequestAsker | undefined;
  name: string;
}) {
  const agent = asker && askerOf(request, asker.agents);
  return agent && asker?.open ? (
    <RecordLink
      data-sub-agent={`request:${request.id}`}
      title={name === agent.title ? undefined : agent.title}
      onClick={() => asker.open?.(agent, `request:${request.id}`)}
    >
      {name}
    </RecordLink>
  ) : (
    <span>{name}</span>
  );
}

function ApprovalTitle({
  request,
  asker,
}: {
  request: PendingRequest;
  asker: RequestAsker | undefined;
}) {
  const [name, title] = approvalTitleParts(
    request.title,
    requestAskerTitle(request, asker?.agents ?? []),
  );
  const approval = request.connector_approval;
  const service = approval?.service;
  const brandedTitle =
    service && title?.endsWith(service) ? (
      <>
        {title.slice(0, -service.length)}
        <span className="chat-connector-title-service">
          <ConnectorMark id={approval?.connector ?? ""} />
          {service}
        </span>
      </>
    ) : (
      title
    );
  return (
    <>
      {name && <RequestAskerName request={request} asker={asker} name={name} />}
      {name && title && " "}
      {brandedTitle}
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
  const regionId = useId();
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
      <div
        className="chat-approval-command"
        data-open={open ? "" : undefined}
        data-cut={cut ? "" : undefined}
      >
        <pre
          ref={box}
          id={regionId}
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
        <Button
          type="button"
          variant="ghost"
          size="quiet"
          data-command-more=""
          aria-expanded={open}
          aria-controls={regionId}
          onClick={() => setOpen(!open)}
        >
          {open
            ? "Show less"
            : lines > 1
              ? `Show all ${lines} lines`
              : "Show the whole command"}
        </Button>
      )}
    </>
  );
}

function isAccessDenyOption(option: IndexedOption["option"]): boolean {
  return option.approval_scope
    ? isDenyOption(option)
    : option.id === "deny" ||
        /^(deny|reject|decline|cancel)\b/i.test(option.label.trim());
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
  canChoose,
  focusTitle = false,
}: {
  request: PendingRequest;
  /** Names the Chat's linked records by their titles. */
  name: RecordName;
  asker?: RequestAsker;
  position: number;
  count: number;
  onStep?: (direction: PagerDirection, focusFrom?: Element | null) => void;
  restorePagerFocus?: PagerFocus | null;
  onPagerFocusRestored?: (requestId: string) => void;
  /** Take focus on the title when shown. */
  focusTitle?: RequestFocus;
  onAnswer: (answer: RequestAnswer) => Promise<void | false>;
  answerInComposer: boolean;
  answerDraft?: AnswerDraft | undefined;
  questionDrafts: QuestionDrafts;
  canChoose: () => boolean;
  /** Successful answers can return to the view that opened the Chat. */
  onAnswered?: (requestId: string, origin: Element | null) => void;
  /** ↓ from the last choice, Esc, or an answer: focus goes back to the message box. */
  onLeave: () => void;
}) {
  const titleId = useId();
  const reasonId = useId();
  const commandId = useId();
  const subjectId = useId();
  const askerId = useId();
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
    const active = document.activeElement;
    if (
      !focusTitle &&
      (active === null ||
        active === document.body ||
        active === restorePagerFocus.from)
    ) {
      const button =
        restorePagerFocus.direction === "prev"
          ? prevButton.current
          : nextButton.current;
      (button ?? title.current)?.focus({ preventScroll: true });
    }
    onPagerFocusRestored?.(request.id);
  }, [focusTitle, restorePagerFocus, onPagerFocusRestored, request.id]);
  const text = answerDraft?.text ?? "";
  const [showCommand, setShowCommand] = useState(false);
  const question = request.request === "question";
  const showAnswerField = question && request.free_text && !answerInComposer;
  const structured = !!request.ticketd?.length;
  const command =
    !question && !structured ? request.command || request.subject : undefined;
  const subject =
    command && request.subject !== command ? request.subject : undefined;
  const exact = command
    ? undefined
    : (request.command ?? (structured ? request.subject : undefined));
  const parts = question ? request.parts : undefined;
  const currentQuestion = parts && openPart(parts, answerDraft?.parts);
  const questionAsker = question
    ? requestAskerTitle(request, asker?.agents ?? [])
    : undefined;
  const {
    submit,
    sending,
    error: refused,
  } = useRequestAnswer(request.id, questionDrafts, {
    onAnswer,
    answerInComposer,
    onSent: (origin, settle) => {
      // The main Chat closes the draft when the request leaves pending,
      // including when live state projects it as expired before a receipt.
      if (onAnswered) {
        onAnswered(request.id, origin);
        return;
      }
      settle();
      if (
        document.activeElement === origin ||
        document.activeElement === document.body
      )
        onLeave();
    },
  });
  // Picking again is the retry.
  const error =
    refused && question && "option_id" in refused.answer
      ? {
          ...refused.failure,
          sentence: `${refused.failure.sentence} Pick again to retry.`,
        }
      : (refused?.failure ?? null);
  // A question about a site offers pictures as choices of their own. The card shows them as a switch, so that
  // its buttons stay the same.
  const offersPictures =
    request.browser_site &&
    request.options.some((option) => option.id.endsWith(PICTURES));
  const options = offersPictures
    ? request.options.filter((option) => !option.id.endsWith(PICTURES))
    : request.options;
  const pictures = !answerDraft?.noPictures;
  const pick = (option_id: string, origin?: Element | null) => {
    const widened = option_id + PICTURES;
    const id =
      pictures && request.options.some((option) => option.id === widened)
        ? widened
        : option_id;
    if (canChoose()) submit({ option_id: id }, origin);
  };
  const selected =
    sending && "option_id" in sending
      ? offersPictures
        ? sending.option_id.replace(PICTURES, "")
        : sending.option_id
      : null;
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
  const indexedOptions: IndexedOption[] = options.map((option, index) => ({
    option,
    index,
  }));
  const connectorApproval = request.connector_approval;
  const access = asksForAccess(request);
  const split =
    question || access ? null : splitApprovalOptions(indexedOptions);
  const leading = {
    slot: "leading",
    options: indexedOptions.filter(({ option }) => isAccessDenyOption(option)),
  };
  const trailing = {
    slot: "trailing",
    options: indexedOptions.filter(({ option }) => !isAccessDenyOption(option)),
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
  const warningId = `${titleId}-connector-warning`;
  const irreversible = isDeleteApproval(connectorApproval);
  const renderApprovalChoice = (
    { option, index }: IndexedOption,
    role: "deny" | "secondary" | "primary",
  ) => {
    const deleteChoice = irreversible && role === "primary";
    return (
      <Button
        key={option.id}
        type="button"
        variant={
          role === "deny"
            ? connectorApproval
              ? "ghost-foreground"
              : "ghost-destructive"
            : deleteChoice
              ? "destructive"
              : role === "primary"
                ? "default"
                : "outline"
        }
        size="compact"
        data-choice={index}
        data-approval-primary={role === "primary" ? "" : undefined}
        busy={sending !== null}
        aria-describedby={deleteChoice ? warningId : undefined}
        aria-keyshortcuts={String(index + 1)}
        onClick={(event) => {
          if (!access || event.detail < 2) pick(option.id);
        }}
      >
        {role === "deny" ? (
          <X aria-hidden />
        ) : deleteChoice ? (
          <Trash2 aria-hidden />
        ) : (
          <Check
            className={cn(role === "secondary" && "text-icon-positive")}
            aria-hidden
          />
        )}
        <span>
          {deleteChoice
            ? deleteLabel(request.title, connectorApproval?.service)
            : option.label}
        </span>
        <ButtonKeyHint>
          {selected === option.id ? <Spinner size={12} /> : index + 1}
        </ButtonKeyHint>
      </Button>
    );
  };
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
            onClick={(event) => {
              if (!access || event.detail < 2) pick(option.id);
            }}
          >
            <span>{option.label}</span>
            {selected === option.id ? (
              <Spinner size={12} aria-hidden />
            ) : (
              index < 9 && <ButtonKeyHint>{index + 1}</ButtonKeyHint>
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
    currentQuestion?.prompt || requestLabel(request)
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
  const pageRequest = (
    direction: PagerDirection,
    event: MouseEvent<HTMLButtonElement>,
  ) => {
    const active = document.activeElement;
    // An access request replaces its card on paging. Keep a way back to the
    // composer by keyboard when the person came from the card or a heading.
    const restoreAfterPointer =
      access &&
      (active === null ||
        active === document.body ||
        (active instanceof HTMLHeadingElement && !active.isContentEditable) ||
        event.currentTarget.closest("[data-request]")?.contains(active));
    onStep?.(
      direction,
      event.detail === 0 ? null : restoreAfterPointer ? active : undefined,
    );
  };
  const pager = count > 1 && (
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
            onClick={(event) => pageRequest("prev", event)}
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
            onClick={(event) => pageRequest("next", event)}
          >
            <ChevronRight aria-hidden />
          </IconButton>
        </>
      )}
    </span>
  );
  const header = (
    <WaitingCardHead
      title={titleContent}
      titleId={titleId}
      titleRef={title}
      titleTabIndex={-1}
      titleDescribedBy={command ? commandId : undefined}
      maxTitleLines={access ? 2 : undefined}
      meta={
        questionAsker ? (
          <span className="chat-question-asker" id={askerId}>
            <RequestAskerName
              request={request}
              asker={asker}
              name={cutTitle(questionAsker)}
            />
          </span>
        ) : undefined
      }
      time={
        <>
          <span className={connectorApproval ? undefined : "sr-only"}>
            Asked{" "}
          </span>
          <Time
            value={request.at}
            format={connectorApproval ? "sentence" : "compact"}
          />
        </>
      }
      aside={pager}
    />
  );
  const approvalBody = (
    // The room that a connector keeps for its details is not for a site.
    <div
      className={cn(
        "chat-approval-content",
        (request.browser_site || request.browser_keep) && "min-h-0!",
      )}
    >
      {header}
      <div className="chat-request-body">
        {subject && (
          <p id={subjectId} className="chat-request-reason">
            <CodeSpans text={subject} />
          </p>
        )}
        {request.reason && (
          <p id={reasonId} className="chat-request-reason">
            <CodeSpans text={request.reason} />
          </p>
        )}
        {request.browser_site && (
          <div className="chat-request-command">
            {/* The closed card says what a yes covers, in the words of Settings. */}
            <Disclosure
              label={
                offersPictures && pictures
                  ? "Look only, with pictures"
                  : "Look only"
              }
              variant="caption"
            >
              <ul className="flex flex-col gap-2 text-ui">
                <li>It can’t click, type or save.</li>
                {offersPictures && (
                  <li>
                    <label className="flex items-center gap-2">
                      <Switch
                        checked={pictures}
                        disabled={sending !== null}
                        onCheckedChange={(on) =>
                          questionDrafts.setPictures(request.id, on)
                        }
                      />
                      {request.browser_site.asker} gets pictures of the page
                    </label>
                  </li>
                )}
                <li>Everything this Chat’s agent runs shares it.</li>
              </ul>
            </Disclosure>
          </div>
        )}
        {request.browser_keep && (
          <KeptPictures request={request.browser_keep.request} />
        )}
        {error && (
          <div className="chat-approval-feedback">
            <FailureState
              size="inline"
              label="Answer not sent"
              detailsVariant="popover"
              failure={error}
              actions={<span>Pick again to retry.</span>}
            />
          </div>
        )}
        {request.connector_approval && (
          <ConnectorApprovalDetails
            approval={request.connector_approval}
            action={requestedAction(
              request.title,
              request.connector_approval.service,
            )}
          />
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
        {(access ? useChoiceRows : !split) && choiceRows}
      </div>
    </div>
  );
  return (
    <Rise
      role="group"
      tabIndex={-1}
      data-request={request.request}
      data-connector-request={access ? "" : undefined}
      data-wait-card={request.request}
      data-parts={parts ? "" : undefined}
      aria-labelledby={
        command && request.subject
          ? `${titleId} ${subject ? subjectId : commandId}`
          : questionAsker
            ? `${askerId} ${titleId}`
            : titleId
      }
      aria-describedby={request.reason ? reasonId : undefined}
      onKeyDown={(event) => {
        // Portaled Details owns its keys and returns focus to its own trigger.
        if (
          event.defaultPrevented ||
          !event.currentTarget.contains(event.target as Node)
        )
          return;
        // Esc inside a request goes back to the message box (CH-54).
        if (event.key === "Escape" && !event.nativeEvent.isComposing) {
          event.preventDefault();
          onLeave();
          return;
        }
        const list = choices(event.currentTarget);
        const onCardHead =
          event.target === title.current ||
          event.target === event.currentTarget;
        if (requestModifierHeld(event)) return;
        const choiceIndex = requestChoiceIndex(event.key);
        // A question in parts moves through its own rows; from its title or
        // card frame the keys still reach the open part.
        if (parts) {
          if (event.shiftKey || event.repeat) return;
          const choice =
            list[choiceIndex ?? (event.key === "ArrowDown" ? 0 : -1)];
          if (!onCardHead || !choice) return;
          event.preventDefault();
          choice.focus();
          if (choiceIndex !== undefined) choice.click();
          return;
        }
        const at = list.indexOf(event.target as HTMLButtonElement);
        // Opening an approval from Inbox or a notification focuses its title
        // so the request is announced before the person chooses an answer.
        const onGrantMenu =
          !question &&
          event.target instanceof HTMLElement &&
          event.target.hasAttribute("data-approval-menu-trigger");
        if (at < 0 && !onCardHead && !onGrantMenu) return;
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          if (onGrantMenu) return;
          event.preventDefault();
          moveRequestChoice(
            list,
            at,
            event.key === "ArrowDown" ? 1 : -1,
            onLeave,
          );
        } else if (choiceIndex !== undefined) {
          const option = options[choiceIndex];
          if (!option) return;
          event.preventDefault();
          if (!event.repeat) pick(option.id);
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
          {connectorApproval ? (
            <div className="chat-connector-review q-scroll">
              {approvalBody}
              <ConnectorApprovalWarnings
                approval={connectorApproval}
                id={warningId}
              />
            </div>
          ) : (
            approvalBody
          )}
          {access && indexedOptions.length > 0 && !useChoiceRows && (
            <div
              className="chat-request-footer"
              data-slot="approval-footer"
              data-connector-choices=""
            >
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
          {split && (
            <ApprovalActions {...split} selected={selected} onPick={pick} />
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
  notes,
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
  /** How many Whiteboard notes go with it. */
  notes: number;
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
          <span className="chat-queue-main" data-to={asked ? "" : undefined}>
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
          {notes > 0 && (
            <span
              className="chat-queue-files"
              role="img"
              aria-label={notes === 1 ? "1 note" : `${notes} notes`}
            >
              <DesktopIcon name="Note" size={14} />
              <span aria-hidden>{notes}</span>
            </span>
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
                    size="icon-compact"
                    aria-describedby={textId}
                    disabled={!move.up}
                    onClick={() => reorder(-1)}
                  >
                    <ArrowUp aria-hidden />
                  </IconButton>
                  <IconButton
                    type="button"
                    label="Move queued message down"
                    size="icon-compact"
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
                  size="icon-compact"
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
                  size="icon-compact"
                  aria-describedby={textId}
                  onClick={onEdit}
                >
                  <Pencil aria-hidden />
                </IconButton>
              )}
              <IconButton
                type="button"
                label="Remove from queue"
                size="icon-compact"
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
  selection: shownSelection,
}: {
  chat: ChatState;
  /** Held by a caller that also needs to know which card shows. */
  selection?: [RequestSelection, (next: RequestSelection) => void];
  /** Targets a specific pending request to select and focus its title once. */
  focusTarget?: RequestFocusTarget;
  /** Focuses the fallback first request title when no paged request is selected. */
  focusFirst?: RequestFocus;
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
  /** Names the sub-agent a request is for. */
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
  const [pagerFocus, setPagerFocus] = useState<
    ({ id: string } & PagerFocus) | null
  >(null);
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
  const stepRequest = (
    direction: PagerDirection,
    focusFrom?: Element | null,
  ) => {
    if (requests.length < 2) return;
    const delta = direction === "next" ? 1 : -1;
    const nextIndex = (activeIndex + delta + requests.length) % requests.length;
    const next = requests[nextIndex];
    if (!next) return;
    setPagerFocus(
      focusFrom === undefined
        ? null
        : { id: next.id, direction, from: focusFrom },
    );
    setSelection({ selectedId: next.id, targetKey });
  };
  const lastChoice = useRef<{
    id: string;
    at: number;
    access: boolean;
  } | null>(null);
  const canChoose = () => {
    if (!request) return false;
    const access = asksForAccess(request);
    const now = performance.now();
    const previous = lastChoice.current;
    if (
      previous &&
      previous.id !== request.id &&
      (access || previous.access) &&
      now - previous.at < 350
    ) {
      return false;
    }
    lastChoice.current = { id: request.id, at: now, access };
    return true;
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
              pagerFocus?.id === request.id ? pagerFocus : null
            }
            onPagerFocusRestored={clearPagerFocus}
            onAnswer={(answer) => onAnswer(request.id, answer)}
            answerInComposer={composerQuestion === request.id}
            answerDraft={activeDraft}
            questionDrafts={questionDrafts}
            canChoose={canChoose}
            onLeave={onLeave}
            {...(onAnswered && { onAnswered })}
            name={recordNamer(chat.links)}
            {...(asker && { asker })}
            focusTitle={focusTitle}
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
  const shared = useSharedNotes(
    useChatClient(),
    chat.id,
    queue.map((queued) => queued.id).join(),
  );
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
              size={16}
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
                  notes={
                    shared?.find((each) => each.message_id === queued.id)?.notes
                      .length ?? 0
                  }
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
