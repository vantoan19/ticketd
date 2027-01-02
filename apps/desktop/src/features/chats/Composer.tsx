import { ComposerNotes } from "@/features/chats/shared-notes";
import {
  takerOf,
  useBesideDesign,
  useCommentsWait,
} from "@/features/artifacts/design/comments/beside";
import { ComposerDesignComments } from "@/features/artifacts/design/comments/ComposerDesignComments";
import { createPortal } from "react-dom";
import {
  useCallback,
  useImperativeHandle,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
  type Ref,
} from "react";
import { Paperclip, Square } from "@/lib/icons";
import { AttachmentList } from "@/features/chats/AttachmentList";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import { AgentFace } from "@/features/agents/AgentFace";
import { HomeSourceMenu } from "@/features/chats/HomeSourceMenu";
import type { LinkRef } from "@/features/chats/client";
import { linksOf, type Token } from "@/features/chats/composer-mentions";
import {
  ComposerField,
  type ComposerMentions,
} from "@/features/chats/ComposerField";
import type { ComposerControls } from "@/features/chats/model";
import {
  addressedControls,
  type ComposerContext,
} from "@/features/chats/recipient";
import { ContextList } from "@/features/discussions/AskComposer";
import "@/features/discussions/discussions.css";
import { SendButton } from "@/features/chats/SendButton";
import {
  NO_ATTACHMENTS,
  pastedFiles,
  type ChatAttachmentInput,
  type ComposerAttachments,
} from "@/features/chats/composer-attachments";
import { ComposerDraft, type SaveResult } from "@/features/chats/drafts";
import { useAgentChat } from "@/features/chats/agent-chat-context";
import { ContinuesNotice } from "@/features/chats/ContinuesNotice";
import { AgentRecipientPicker } from "@/features/chats/AgentRecipientPicker";
import type { AgentChoice } from "@/features/chats/recipient";
import {
  linuxClipboardPickerType,
  readLinuxClipboardImage,
  redactedLinuxPaste,
} from "@/features/chats/linux-clipboard";

type Submit = (
  text: string,
  links: LinkRef[],
  files?: ChatAttachmentInput[],
  /** The saved Agent this message is for, fixed when it was submitted. */
  recipient?: string,
  /** Context sections this one message leaves out. */
  excluded?: string[],
) => Promise<SaveResult>;

const NO_TOKENS: Token[] = [];

/**
 * The message box and its control row. The send button's word comes from
 * `controls`; the text is kept until the action it was typed for succeeds, so
 * a refused send never loses what was written. Enter does what the button
 * says (Queue while a turn runs), Shift+Enter adds a line, and Cmd/Ctrl+Enter
 * steers the running turn where the harness can: the draft, or with an empty
 * box the top queued message (`onSteerHead`).
 * Stop shows whenever `onStop` is given, with an accessible name. While a turn
 * runs and the box is empty, Stop takes Queue's place; typing or attaching a
 * file brings Queue back beside Stop.
 */
export function Composer({
  placeholder,
  placeholderFor,
  controls,
  initialText = "",
  initialTokens = [],
  onText,
  answeringQuestion,
  mentions,
  context,
  turnRecipient,
  addressed,
  queue,
  above,
  onSend,
  onQueue,
  onSteerHead,
  onStop,
  stopLabel = "Stop",
  stopKey = true,
  stopping = false,
  beforeStop,
  leading,
  onArrowUpFromEmpty,
  inputRef,
  autoFocus = false,
  framed = true,
  allowEmptySubmit = false,
  hasLineComments = false,
  hasQuotes = hasLineComments,
  pictureComments = false,
  retryRef,
  attachments: initialAttachments = NO_ATTACHMENTS,
  draft: sharedDraft,
}: {
  /**
   * Draws its own ring. In a Chat the composer is the last part of the tray,
   * which draws the one ring for the notice, the dock and the box (CH-22).
   */
  framed?: boolean;
  /** Allows submitting when external kept attachments satisfy the message even if text is empty. */
  allowEmptySubmit?: boolean;
  hasLineComments?: boolean;
  hasQuotes?: boolean;
  pictureComments?: boolean;
  /** Repeats the refused action with the current draft, including Queue. */
  retryRef?: Ref<() => void>;
  placeholder: string;
  /** What the box says while a saved Agent will answer. */
  placeholderFor?: ((agent: string) => string | undefined) | undefined;
  /** Computed from the text the composer reports through `onText`. */
  controls: (text: string, hasAttachments: boolean) => ComposerControls;
  initialText?: string;
  initialTokens?: Token[];
  answeringQuestion?: string | undefined;
  onText?: (text: string, tokens: Token[]) => void;
  /** The `#`, `@` and `/` menus; without it the box is plain text. */
  mentions?: ComposerMentions | undefined;
  /** Offers the Context list where a saved Agent would answer. */
  context?: ComposerContext | undefined;
  /**
   * Who the running turn answers: an Agent ID, or null for the Chat's own
   * Harness. Absent while no turn runs.
   */
  turnRecipient?: string | null | undefined;
  /** Who a handoff makes the next message for, in place of the draft's pick. */
  addressed?:
    | {
        agent: AgentChoice | null;
        /** Picked and not sent: sending is the handoff. */
        picked: boolean;
        onPick: (agent: AgentChoice | null) => void;
      }
    | undefined;
  /** Shown at the top of the box above quotes and the text input. */
  queue?: ReactNode;
  /** Shown inside the box above the text, such as quotes added to the Chat. */
  above?: ReactNode;
  /**
   * Send, steer or answer. Resolve to clear the box; reject to keep the text.
   * `links` are the records mentioned with `#`, linked as the message is sent.
   */
  onSend: Submit;
  onQueue?: Submit;
  /** Cmd/Ctrl+Enter in an empty box while steerable: steer the top queued message. */
  onSteerHead?: () => void;
  attachments?: ComposerAttachments;
  draft?: ComposerDraft;
  /** Pass only while a turn is in progress. */
  onStop?: () => void;
  /** What Stop says it stops: "Stop 2 sub-agents". */
  stopLabel?: string;
  /** Esc stops too, which Stop says; false while only sub-agents run. */
  stopKey?: boolean;
  /** Stop was asked for and has not finished: Stop waits. */
  stopping?: boolean;
  /** Context count or worktree control, before attachment and send actions. */
  beforeStop?: ReactNode;
  /** The row's start: the harness's model and permission triggers (#368). */
  leading?: ReactNode;
  /** ↑ in an empty box: a waiting request takes focus, or the last sent message is recalled. */
  onArrowUpFromEmpty?: () => void;
  inputRef?: Ref<HTMLTextAreaElement>;
  autoFocus?: boolean;
}) {
  const { homeAgent, homeMenu, discussion, contextSlot } = useAgentChat();
  const [contextOpen, setContextOpen] = useState(false);
  const [localDraft] = useState(
    () =>
      sharedDraft ??
      new ComposerDraft(initialAttachments, initialText, initialTokens),
  );
  const draft = sharedDraft ?? localDraft;
  const design = useBesideDesign(draft);
  const commentsWait = useCommentsWait(draft);
  const { attachments } = draft;
  const {
    text: draftText,
    tokens: draftTokens,
    items,
    failedAction,
    saving,
    transfer,
    recipient: chosen,
    skipped,
    queueEdits,
    notes,
    held,
  } = useSyncExternalStore(draft.subscribe, draft.snapshot);
  const { questions } = draft;
  const answers = useSyncExternalStore(questions.subscribe, questions.snapshot);
  const answer = answeringQuestion ? answers.get(answeringQuestion) : undefined;
  // An answer goes to whoever asked, never to the draft's recipient.
  const recipient = answeringQuestion
    ? null
    : addressed
      ? addressed.agent
      : chosen;
  const agents = mentions?.agents;
  // An Agent on another Chat app takes a new message, never a queued one.
  const elsewhere =
    recipient && !addressed
      ? mentions?.elsewhere?.find((agent) => agent.id === recipient.id)
      : undefined;
  const continuing = queueEdits.length === 0 ? elsewhere : undefined;
  const unavailable = Boolean(
    recipient &&
    agents &&
    !continuing &&
    !addressed &&
    !agents.some((agent) => agent.id === recipient.id),
  );
  const text = answeringQuestion ? (answer?.text ?? "") : draftText;
  const tokens = answeringQuestion
    ? (answer?.tokens ?? NO_TOKENS)
    : draftTokens;
  const answeredBy = answeringQuestion
    ? null
    : (recipient ?? context?.answering ?? null);
  // The fixed Home identity stands in for the picker when it owns the draft.
  const shownRecipient =
    answeredBy && answeredBy.id !== homeAgent?.id ? answeredBy : null;
  const load = context?.load;
  const loadContext = useCallback(
    async () =>
      (await load?.(
        recipient?.id,
        text.trim(),
        linksOf(tokens),
        Boolean(continuing),
      )) ?? [],
    [load, recipient?.id, text, tokens, continuing],
  );
  const busy = saving || transfer !== null;
  /** A discussion draws Context beside what the Chat is about. */
  const inPlace = (context: ReactNode) =>
    discussion && contextSlot ? createPortal(context, contextSlot) : context;
  const filePicker = useRef<HTMLInputElement>(null);
  const clipboardFilePicker = useRef<HTMLInputElement>(null);
  const clipboardImagePicker = useRef<HTMLInputElement>(null);
  const [receivingClipboardFiles, setReceivingClipboardFiles] = useState(false);
  const bindClipboardFilePicker = useCallback(
    (picker: HTMLInputElement | null) => {
      clipboardFilePicker.current = picker;
      if (!picker) return;
      const canceled = () => setReceivingClipboardFiles(false);
      picker.addEventListener("cancel", canceled);
      return () => {
        clipboardFilePicker.current = null;
        picker.removeEventListener("cancel", canceled);
      };
    },
    [],
  );
  const clipboardPickerType = linuxClipboardPickerType();
  const setText = (next: string, nextTokens: Token[] = []) => {
    if (draft.locked()) return;
    const changed = answeringQuestion
      ? questions.setText(answeringQuestion, next, {
          tokens: nextTokens,
          inComposer: true,
        })
      : draft.setText(next, nextTokens);
    if (changed) onText?.(next, nextTokens);
  };
  const files = items.flatMap((item) =>
    item.state === "ready" ? [item.content] : [],
  );
  const waiting = receivingClipboardFiles || items.length !== files.length;
  // Comments waiting beside the Chat go with a message that is only words: a
  // Design's Send cannot carry anything else.
  const plain = (current: {
    queueEdits: string[];
    notes: string[];
    recipient: unknown;
    skipped: string[];
    tokens: Token[];
  }) =>
    !current.queueEdits.length &&
    !current.notes.length &&
    !current.recipient &&
    !current.skipped.length &&
    !linksOf(current.tokens).length;
  // Then they are enough to send. Files or an answer go without them.
  const comments =
    commentsWait &&
    !addressed &&
    !answeringQuestion &&
    !hasQuotes &&
    items.length === 0 &&
    plain({ queueEdits, notes, recipient, skipped, tokens });
  const lineComments = hasLineComments && !answeringQuestion;
  const hasContent = items.length > 0 || comments || lineComments;
  const hasInput = text.trim() !== "" || hasContent;
  const own = controls(text, hasContent);
  // A new Chat does not wait for this one's turn: Send only, never Queue or Steer.
  const available: ComposerControls = continuing
    ? { send: "send", enabled: hasInput }
    : addressed
      ? own
      : addressedControls(
          own,
          recipient?.id ?? null,
          answeringQuestion ? undefined : turnRecipient,
          !unavailable,
        );
  const explicitSend: ComposerControls =
    pictureComments && !answeringQuestion
      ? {
          send: "send",
          enabled:
            available.enabled &&
            (available.send !== "queue" || Boolean(available.steers)),
          ...(available.send === "queue" &&
            !available.steers && {
              effect: "Send the picture comments after this turn ends.",
            }),
        }
      : available;
  const state =
    waiting || transfer !== null
      ? {
          ...explicitSend,
          enabled: false,
          ...(explicitSend.queues !== undefined && { queues: false }),
          ...(explicitSend.steers !== undefined && { steers: false }),
        }
      : explicitSend;
  const primary = state.send === "queue" ? onQueue : onSend;
  const submit = (action: Submit | undefined) => {
    const current = draft.snapshot();
    const submittedAnswer = answeringQuestion
      ? questions.snapshot().get(answeringQuestion)
      : undefined;
    const message = (
      answeringQuestion ? (submittedAnswer?.text ?? "") : current.text
    ).trim();
    const selected = current.items.flatMap((item) =>
      item.state === "ready" ? [item.content] : [],
    );
    // Comments that wait on the Design beside this Chat go with the words of the
    // ordinary Send. A picked or waiting handoff owns its own send and queue.
    const take =
      design &&
      !addressed &&
      !selected.length &&
      !answeringQuestion &&
      !hasQuotes &&
      action === primary &&
      plain(current)
        ? takerOf(draft)
        : undefined;
    if (
      !action ||
      draft.locked() ||
      receivingClipboardFiles ||
      current.items.length !== selected.length ||
      (answeringQuestion && (action !== onSend || current.items.length > 0)) ||
      (!allowEmptySubmit &&
        !message &&
        !selected.length &&
        !lineComments &&
        !(comments && take))
    )
      return;
    const links = linksOf(
      answeringQuestion
        ? (submittedAnswer?.tokens ?? NO_TOKENS)
        : current.tokens,
    );
    if (take && (message || comments)) {
      draft.save("send", () => take(message), false);
      return;
    }
    // A handoff says by itself who the message is for.
    const to =
      answeringQuestion || addressed?.picked
        ? undefined
        : current.recipient?.id;
    // Words no Agent answers are given nothing to leave out.
    const leftOut = answeredBy && !unavailable ? current.skipped : [];
    draft.save(
      action === onQueue ? "queue" : "send",
      () =>
        leftOut.length
          ? action(
              message,
              links,
              selected.length ? selected : undefined,
              to,
              leftOut,
            )
          : to
            ? action(message, links, selected.length ? selected : undefined, to)
            : selected.length
              ? action(message, links, selected)
              : action(message, links),
      Boolean(answeringQuestion),
    );
  };
  useImperativeHandle(retryRef, () => () => {
    if (
      failedAction === "queue" &&
      (state.queues || (state.send === "queue" && state.enabled))
    )
      submit(onQueue);
    else if (
      failedAction === "send" &&
      state.enabled &&
      (state.send !== "queue" || state.steers)
    )
      submit(onSend);
  });
  const replaceQueueWithStop =
    Boolean(onStop) && state.send === "queue" && !hasInput;
  const submitQueue = () => {
    if (state.queues) submit(onQueue);
  };
  const addPickedFiles = (input: HTMLInputElement) => {
    if (!draft.locked()) attachments.add(Array.from(input.files ?? []));
    input.value = "";
  };
  return (
    <>
      {design && <ComposerDesignComments design={design} box={draft} />}
      <ComposerNotes ids={notes} held={held} onRemove={draft.removeNote} />
      <form
        className="chat-composer"
        data-bare={framed ? undefined : ""}
        data-discussion={discussion ? "" : undefined}
        data-home={homeAgent ? "" : undefined}
        onSubmit={(event) => {
          event.preventDefault();
          if (state.enabled) submit(primary);
        }}
        onPaste={(event) => {
          if (draft.locked()) {
            event.preventDefault();
            return;
          }
          if (attachments === NO_ATTACHMENTS) return;
          const clipboard = event.clipboardData;
          const files = pastedFiles(clipboard);
          if (files.length) {
            event.preventDefault();
            attachments.add(files);
            return;
          }
          if (
            clipboardImagePicker.current &&
            event.isTrusted &&
            redactedLinuxPaste(clipboard)
          ) {
            // An empty DOM payload can also be text left to WebKit's native paste.
            attachments.addClipboardImage(
              readLinuxClipboardImage(clipboardImagePicker.current),
            );
            return;
          }
          // Newer WebKitGTK hides the URI values for clipboard files from the DOM.
          if (
            clipboardFilePicker.current &&
            event.isTrusted &&
            !busy &&
            !receivingClipboardFiles &&
            clipboard.types.includes("text/uri-list") &&
            !clipboard.getData("text/uri-list") &&
            !clipboard.getData("text/plain") &&
            !clipboard.getData("text/html")
          ) {
            try {
              clipboardFilePicker.current.showPicker();
            } catch {
              // WebKit can decline a picker when there is no active gesture.
              return;
            }
            event.preventDefault();
            setReceivingClipboardFiles(true);
          }
        }}
      >
        {queue}
        {above}
        {recipient && unavailable && (
          <p className="px-3 pt-2 text-xs" role="alert">
            {elsewhere
              ? `${recipient.name} answers in a new Chat, and a queued message can’t move there.`
              : `${recipient.name} is no longer available. Your draft is kept.`}
          </p>
        )}
        <AttachmentList
          items={items}
          busy={busy}
          onRetry={(id) => {
            if (!draft.locked()) attachments.retry(id);
          }}
          onRemove={(id) => {
            if (!draft.locked()) attachments.remove(new Set([id]));
          }}
        />
        {continuing && <ContinuesNotice agent={continuing} />}
        <ComposerField
          inputRef={inputRef}
          placeholder={
            (answeredBy && placeholderFor?.(answeredBy.name)) || placeholder
          }
          text={text}
          tokens={tokens}
          mentions={mentions}
          elsewhereRefused={queueEdits.length > 0}
          onAgent={
            answeringQuestion ? undefined : (agent) => draft.setRecipient(agent)
          }
          autoFocus={autoFocus}
          readOnly={busy}
          onChange={setText}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (
              event.key === "ArrowUp" &&
              onArrowUpFromEmpty &&
              text === "" &&
              items.length === 0 &&
              !busy &&
              !event.shiftKey &&
              !event.metaKey &&
              !event.ctrlKey &&
              !event.altKey
            ) {
              event.preventDefault();
              onArrowUpFromEmpty();
              return;
            }
            if (event.key !== "Enter" || event.shiftKey) return;
            const steerShortcut = event.metaKey || event.ctrlKey;
            if (answeringQuestion && steerShortcut) return;
            event.preventDefault();
            if (steerShortcut && state.steers !== undefined) {
              if (!state.steers) return;
              // Comments alone are nothing to steer with.
              if (state.enabled && !(comments && !text.trim())) submit(onSend);
              else if (!hasInput || (comments && !text.trim())) onSteerHead?.();
            } else if (steerShortcut && state.queues !== undefined)
              submitQueue();
            else if (state.enabled) submit(primary);
          }}
        />
        {/* The harness's own controls lead and give up width first; the row
          never wraps, so the composer keeps one height as a turn starts and
          ends (STATIC-6). */}
        <div
          className="chat-composer-row"
          data-queue={
            state.send === "queue" && !replaceQueueWithStop ? "" : undefined
          }
        >
          {shownRecipient && (
            <AgentRecipientPicker
              recipient={shownRecipient}
              chosen={Boolean(recipient) && !addressed}
              choices={agents}
              elsewhere={mentions?.elsewhere}
              elsewhereRefused={queueEdits.length > 0}
              disabled={busy}
              onPick={(agent) =>
                addressed ? addressed.onPick(agent) : draft.setRecipient(agent)
              }
              {...(discussion &&
                attachments !== NO_ATTACHMENTS && {
                  onAttach: () => filePicker.current?.click(),
                })}
            />
          )}
          {homeAgent && !shownRecipient && (
            <Tooltip content={`Sending to ${homeAgent.name}`}>
              <span
                data-recipient=""
                className="chat-home-recipient"
                role="img"
                aria-label={`Sending to ${homeAgent.name}`}
              >
                <AgentFace agent={homeAgent} size={20} />
              </span>
            </Tooltip>
          )}
          {leading}
          <div className="chat-composer-end">
            {items.length > files.length && (
              <span className="chat-send-wait">
                {items.length - files.length === 1
                  ? "1 file isn’t ready"
                  : `${items.length - files.length} files aren’t ready`}
              </span>
            )}
            {beforeStop}
            {answeredBy &&
              !unavailable &&
              inPlace(
                <ContextList
                  owner={answeredBy.id}
                  load={loadContext}
                  quotedFrom="Quoted from the source"
                  fixedInstructions
                  excluded={skipped}
                  onExclude={(ids) => draft.setSkipped(ids)}
                  {...(homeAgent && {
                    open: contextOpen,
                    onOpenChange: setContextOpen,
                  })}
                />,
              )}
            {attachments !== NO_ATTACHMENTS && (
              <>
                <input
                  ref={filePicker}
                  type="file"
                  multiple
                  hidden
                  aria-label="Choose files to attach"
                  onChange={(event) => addPickedFiles(event.currentTarget)}
                />
                {clipboardPickerType && (
                  <>
                    <input
                      ref={bindClipboardFilePicker}
                      type="file"
                      multiple
                      hidden
                      accept={clipboardPickerType}
                      onChange={(event) => {
                        setReceivingClipboardFiles(false);
                        addPickedFiles(event.currentTarget);
                      }}
                    />
                    <input
                      ref={clipboardImagePicker}
                      type="file"
                      multiple
                      hidden
                    />
                  </>
                )}
                {/* A discussion's box attaches from its Agent menu, and an
                  Agent's Home from the plus beside Send. */}
                {!homeAgent && !(discussion && shownRecipient) && (
                  <IconButton
                    type="button"
                    variant="ghost"
                    size="icon-compact"
                    label="Attach files"
                    disabled={busy}
                    onClick={() => filePicker.current?.click()}
                  >
                    <Paperclip aria-hidden />
                  </IconButton>
                )}
              </>
            )}
            {homeAgent && (homeMenu || (answeredBy && !unavailable)) ? (
              <HomeSourceMenu
                disabled={busy}
                onAttach={
                  attachments === NO_ATTACHMENTS
                    ? undefined
                    : () => filePicker.current?.click()
                }
                onContext={
                  answeredBy && !unavailable
                    ? () => setContextOpen(true)
                    : undefined
                }
                items={homeMenu}
              />
            ) : (
              homeAgent &&
              attachments !== NO_ATTACHMENTS && (
                <IconButton
                  type="button"
                  variant="ghost"
                  size="icon-compact"
                  label="Attach a source"
                  disabled={busy}
                  onClick={() => filePicker.current?.click()}
                >
                  <Paperclip aria-hidden />
                </IconButton>
              )
            )}
            {onStop && (
              <IconButton
                type="button"
                variant="ghost-foreground"
                size="icon-compact"
                label={stopLabel}
                {...(stopKey && {
                  shortcut: "Esc",
                  "aria-keyshortcuts": "Escape",
                })}
                disabled={stopping}
                onClick={onStop}
                tooltipSide="top"
                tooltipWhenDisabled
              >
                {/* Filled and small, the stop sign does not read as a checkbox. */}
                <Square
                  className="chat-stop-mark"
                  fill="currentColor"
                  aria-hidden
                />
              </IconButton>
            )}
            {!replaceQueueWithStop && (
              <SendButton
                controls={state}
                busy={busy}
                onSteer={() => submit(onSend)}
                onQueue={submitQueue}
              />
            )}
          </div>
        </div>
      </form>
    </>
  );
}
