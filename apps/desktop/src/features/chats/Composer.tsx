import { MidName } from "@/features/chats/MidName";
import {
  useCallback,
  useImperativeHandle,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
  type Ref,
} from "react";
import {
  TriangleAlert,
  File,
  Paperclip,
  RotateCcw,
  Square,
  X,
} from "@/lib/icons";
import { formatSize } from "@/features/attachments/format-size";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { Spinner } from "@/components/ui/spinner";
import { Tooltip } from "@/components/ui/tooltip";
import type { LinkRef } from "@/features/chats/client";
import { linksOf, type Token } from "@/features/chats/composer-mentions";
import {
  ComposerField,
  type ComposerMentions,
} from "@/features/chats/ComposerField";
import type { ComposerControls } from "@/features/chats/model";
import { SendButton } from "@/features/chats/SendButton";
import {
  NO_ATTACHMENTS,
  type ChatAttachmentInput,
  type ComposerAttachments,
} from "@/features/chats/composer-attachments";
import { ComposerDraft, type SaveResult } from "@/features/chats/drafts";
import {
  linuxClipboardPickerType,
  readLinuxClipboardImage,
  redactedLinuxPaste,
} from "@/features/chats/linux-clipboard";

type Submit = (
  text: string,
  links: LinkRef[],
  files?: ChatAttachmentInput[],
) => Promise<SaveResult>;

const NO_TOKENS: Token[] = [];

function isImage<T extends { state: string }>(
  item: T,
): item is T & { state: "ready"; content: ChatAttachmentInput } {
  return (
    item.state === "ready" &&
    (item as T & { content: ChatAttachmentInput }).content.dataUrl.startsWith(
      "data:image/",
    )
  );
}

/** "PDF · 96 KB": the kind its name says and the size of what will be sent. */
function fileFacts({ name, dataUrl }: ChatAttachmentInput, size?: number) {
  const dot = name.lastIndexOf(".");
  const data = dataUrl.slice(dataUrl.indexOf(",") + 1);
  const bytes = size ?? Math.floor((data.replace(/=+$/, "").length * 3) / 4);
  return [
    ...(dot > 0 ? [name.slice(dot + 1).toUpperCase()] : []),
    formatSize(bytes),
  ].join(" · ");
}

/**
 * The message box and its control row. The send button's word comes from
 * `controls`; the text is kept until the action it was typed for succeeds, so
 * a refused send never loses what was written. Enter does what the button
 * says (Queue while a turn runs), Shift+Enter adds a line, and Cmd/Ctrl+Enter
 * steers the running turn where the harness can: the draft, or with an empty
 * box the top queued message (`onSteerHead`).
 * Stop shows whenever `onStop` is given, with its visible label. While a turn
 * runs and the box is empty, Stop takes Queue's place; typing or attaching a
 * file brings Queue back beside Stop.
 */
export function Composer({
  placeholder,
  controls,
  initialText = "",
  initialTokens = [],
  onText,
  answeringQuestion,
  mentions,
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
  /** Repeats the refused action with the current draft, including Queue. */
  retryRef?: Ref<() => void>;
  placeholder: string;
  /** Computed from the text the composer reports through `onText`. */
  controls: (text: string, hasAttachments: boolean) => ComposerControls;
  initialText?: string;
  initialTokens?: Token[];
  answeringQuestion?: string | undefined;
  onText?: (text: string, tokens: Token[]) => void;
  /** The `#`, `@` and `/` menus; without it the box is plain text. */
  mentions?: ComposerMentions | undefined;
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
  const [localDraft] = useState(
    () =>
      sharedDraft ??
      new ComposerDraft(initialAttachments, initialText, initialTokens),
  );
  const draft = sharedDraft ?? localDraft;
  const { attachments } = draft;
  const {
    text: draftText,
    tokens: draftTokens,
    items,
    failedAction,
    saving,
    transfer,
  } = useSyncExternalStore(draft.subscribe, draft.snapshot);
  const { questions } = draft;
  const answers = useSyncExternalStore(questions.subscribe, questions.snapshot);
  const answer = answeringQuestion ? answers.get(answeringQuestion) : undefined;
  const text = answeringQuestion ? (answer?.text ?? "") : draftText;
  const tokens = answeringQuestion
    ? (answer?.tokens ?? NO_TOKENS)
    : draftTokens;
  const busy = saving || transfer !== null;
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
  const available = controls(text, items.length > 0);
  const state =
    waiting || transfer !== null
      ? {
          ...available,
          enabled: false,
          ...(available.queues !== undefined && { queues: false }),
          ...(available.steers !== undefined && { steers: false }),
        }
      : available;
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
    if (
      !action ||
      draft.locked() ||
      receivingClipboardFiles ||
      current.items.length !== selected.length ||
      (answeringQuestion && (action !== onSend || current.items.length > 0)) ||
      (!allowEmptySubmit && !message && !selected.length)
    )
      return;
    const links = linksOf(
      answeringQuestion
        ? (submittedAnswer?.tokens ?? NO_TOKENS)
        : current.tokens,
    );
    draft.save(
      action === onQueue ? "queue" : "send",
      () =>
        selected.length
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
  const hasInput = text.trim() !== "" || items.length > 0;
  const replaceQueueWithStop =
    Boolean(onStop) && state.send === "queue" && !hasInput;
  const primary = state.send === "queue" ? onQueue : onSend;
  const submitQueue = () => {
    if (state.queues) submit(onQueue);
  };
  const addPickedFiles = (input: HTMLInputElement) => {
    if (!draft.locked()) attachments.add(Array.from(input.files ?? []));
    input.value = "";
  };
  return (
    <form
      className="chat-composer"
      data-bare={framed ? undefined : ""}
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
        // The file list and file items can describe the same clipboard data.
        const pastedFiles = Array.from(clipboard.files);
        if (!pastedFiles.length) {
          for (const item of Array.from(clipboard.items ?? [])) {
            if (item.kind !== "file") continue;
            const file = item.getAsFile();
            if (file) pastedFiles.push(file);
          }
        }
        if (pastedFiles.length) {
          event.preventDefault();
          attachments.add(pastedFiles);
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
      {items.length > 0 && (
        <ul className="chat-attachments" aria-label="Message attachments">
          {items.map((item) => (
            <li
              key={item.id}
              data-image={isImage(item) ? "" : undefined}
              data-failed={item.state === "failed" ? "" : undefined}
            >
              {isImage(item) ? (
                <img src={item.content.dataUrl} alt={item.name} />
              ) : item.state === "capturing" ? (
                <Spinner size={16} aria-hidden />
              ) : item.state === "failed" ? (
                <TriangleAlert aria-hidden />
              ) : (
                <File aria-hidden />
              )}
              <span className="chat-attached">
                <MidName name={item.name} className="chat-attached-name" />
                <small>
                  {item.state === "capturing" && (
                    <span role="status">
                      {item.size === undefined
                        ? "Reading…"
                        : `Reading ${formatSize(item.size)}…`}
                    </span>
                  )}
                  {item.state === "failed" && (
                    <span role="alert">{item.error}</span>
                  )}
                  {item.state === "failed" &&
                    !item.source &&
                    !item.overLimit &&
                    (item.dropped
                      ? " Drop the file again to retry."
                      : " Paste the screenshot again to retry.")}
                  {item.state === "ready" && fileFacts(item.content, item.size)}
                </small>
              </span>
              {item.state === "failed" && item.source && !item.overLimit && (
                <IconButton
                  type="button"
                  variant="ghost"
                  size="icon-compact"
                  label={`Retry ${item.name}`}
                  disabled={busy}
                  onClick={() => {
                    if (!draft.locked()) attachments.retry(item.id);
                  }}
                >
                  <RotateCcw aria-hidden />
                </IconButton>
              )}
              <IconButton
                type="button"
                variant="ghost"
                size="icon-compact"
                label={`Remove ${item.name}`}
                disabled={busy}
                onClick={() => {
                  if (!draft.locked()) attachments.remove(new Set([item.id]));
                }}
              >
                <X aria-hidden />
              </IconButton>
            </li>
          ))}
        </ul>
      )}
      <ComposerField
        inputRef={inputRef}
        placeholder={placeholder}
        text={text}
        tokens={tokens}
        mentions={mentions}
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
            if (state.enabled) submit(onSend);
            else if (text.trim() === "" && items.length === 0) onSteerHead?.();
          } else if (steerShortcut && state.queues !== undefined) submitQueue();
          else if (state.enabled) submit(primary);
        }}
      />
      {/* The harness's own controls lead and give up width first; the row
          never wraps, so the composer keeps one height as a turn starts and
          ends (STATIC-6). */}
      <div className="chat-composer-row">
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
            </>
          )}
          {onStop && (
            <Tooltip
              content={stopLabel}
              fallbackSide="bottom"
              {...(stopKey && { shortcut: "Esc" })}
            >
              <Button
                type="button"
                variant={replaceQueueWithStop ? "secondary" : "ghost"}
                size="compact"
                aria-label={stopLabel}
                {...(stopKey && { "aria-keyshortcuts": "Escape" })}
                disabled={stopping}
                onClick={onStop}
              >
                {/* Filled and small, the stop sign does not read as a checkbox. */}
                <Square
                  className="chat-stop-mark"
                  fill="currentColor"
                  aria-hidden
                />
                Stop
              </Button>
            </Tooltip>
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
  );
}
