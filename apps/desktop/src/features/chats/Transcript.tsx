import { Card } from "@/components/ui/card";
import {
  ConnectorReceipt,
  type ConnectorReceiptEntry,
  ConnectorStepDetails,
  UnconfirmedChanges,
} from "@/features/chats/ConnectorReceipt";
import {
  blockedInSettings,
  connectorProblem,
  serviceName,
} from "@/features/chats/connector-steps";
import {
  ConnectorNamesContext,
  useInstalledConnectorNames,
} from "@/features/chats/connector-names";
import { ChatConnectorRecovery } from "@/features/chats/ChatConnectorRecovery";
import type { ConnectorRecovery } from "@/lib/api/bindings/ConnectorRecovery";
import { ConnectorMark } from "@/features/settings/plugins/PluginsPicture";
import { ConnectorLogosContext } from "@/features/settings/plugins/connector-logos";
import { NoteSentence } from "@/features/chats/note-receipt";
import { BoardChatContext } from "@/features/chats/board-chat";
import { SentNotes } from "@/features/chats/shared-notes";
import { SentDesign } from "@/features/artifacts/design/comments/sent-design";
import { useSentDesigns } from "@/features/artifacts/design/comments/use-sent-designs";
import type { DesignSentLine } from "@/lib/api/design-requests";
import { useSharedNotes } from "@/features/chats/use-shared-notes";
import {
  useAskedAgent,
  useCanSendQueued,
} from "@/features/chats/recipient-context";
import { useAgentChat } from "@/features/chats/agent-chat-context";
import { AgentResults } from "@/features/chats/AgentResults";
import { AgentReplyMenu } from "@/features/chats/AgentReplyMenu";
import { AdviceFold } from "@/features/chats/AdviceFold";
import {
  AgentAuthor,
  MessageRecipient,
  MessageReferenceList,
} from "@/features/chats/AgentParts";
import { TurnArtifactCards } from "@/features/artifacts/chat/TurnArtifactCards";
import { renderedLines } from "@/components/ui/rendered-lines";
import { failureText } from "@/lib/api/describe-failure";
import {
  FileLineText,
  InlineCodeChip,
  type FileLineOpenHandler,
} from "@/features/markdown/MarkdownDocument";
import {
  Fragment,
  createContext,
  memo,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type MouseEvent,
  type ReactNode,
  type Ref,
} from "react";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import {
  ContextMenuItem,
  ContextMenuSeparator,
} from "@/components/ui/context-menu";
import { useCopyText } from "@/components/ui/use-copy-text";
import { addQuote, chatSource, NEW_CHAT } from "@/features/chats/quotes";
import type { LucideIcon } from "lucide-react";
import {
  AlertCircle,
  ArrowDown,
  Check,
  ChevronDown,
  ChevronRight,
  Clock,
  Copy,
  Download,
  ExternalLink,
  Eye,
  FilePlus2,
  FileText,
  Globe,
  Info,
  MessageSquare,
  MessageSquarePlus,
  MessageSquareText,
  Pencil,
  CornerDownRight,
  RotateCcw,
  Search,
  Square,
  SquarePlus,
  Terminal,
  Trash2,
  Wrench,
} from "@/lib/icons";
import {
  isHttpWebUrl,
  useWebLinkNavigation,
} from "@/features/tabs/web-link-routing";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { Spinner } from "@/components/ui/spinner";
import { FailureAlert } from "@/components/ui/failure-alert";
import type { ChatHistoryRead } from "@/features/chats/use-chats";
import { BackgroundTaskBadge } from "./BackgroundTaskBadge";
import { CROWD, TranscriptCrowd } from "./TranscriptCrowd";
import { BackgroundTasksContext, useStepTask } from "./background-task-context";
import { turnHarnesses } from "./turn-harness";
import { SetAsideDivider } from "./handover/Afterwards";
import { HandoverTranscriptContext, type RanOn } from "./handover/chat-context";
import { HandoverDivider, HarnessAuthor } from "./handover/HandoverDivider";
import { SentAlong } from "./handover/SentAlong";
import { handoverFacts } from "./handover/transcript-facts";
import { KIND_ICONS } from "./background-task-words";
import { RecordLink } from "@/components/ui/record-link";
import { RecordChipMenu } from "@/components/ui/record-link-menu";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import { CopyButton } from "@/components/ui/copy-button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  ChatSendToChatProvider,
  TranscriptMarkdown,
  type SendToChatHandler,
} from "./ChatMarkdown";
import {
  ChatSentAttachments,
  ChatWorkspaceImages,
} from "./ChatTranscriptMedia";
import { ChatGitCommitCards } from "./ChatGitCommitCard";
import { StepPictures } from "./StepPictures";
import { TurnScreenshots } from "./TurnScreenshots";
import "./chat-results.css";
import { draftOf } from "./drafts";
import { openFileLineTarget, type OpenChatFile } from "./chat-file-tabs";
import { type TabTarget } from "@/features/tabs/owner-tabs";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import {
  useChatClient,
  type ChatSharedNotes,
  type ChatAttachment,
  type ChatFileDiff,
  type ChatState,
  type RecordChange,
  type Step,
  type StepPicture,
  type TicketdCall,
  type TranscriptItem,
  type ItemOf,
  type LinkedRecord,
  type SubAgent,
  type ViewResponse,
} from "@/features/chats/client";
import { InlineDiffView } from "@/features/chats/InlineDiffView";
import { useTranscriptDetail } from "@/features/chats/transcript-detail";
import { NoteCaption } from "@/features/chats/SubAgentNotices";
import {
  FilesSummary,
  PlanCard,
  ReasoningRow,
} from "@/features/chats/TurnReports";
import { TurnChecks } from "@/features/chats/TurnChecks";
import {
  binarySize,
  canPickHistoryMessage,
  duration,
  plainOutput,
  receiptLine,
  connectorAction,
  stepWords,
  targetLines,
  failureMarkerMatches,
  stopMarkerText,
  workedFor,
  isLive,
  turnRuns,
  lastOf,
  partsDeltaRoot,
  textDeltaRoot,
  recordNamer,
  type RecordName,
  type TranscriptPart,
  type Stretch,
  type Turn,
  type TurnRow,
  type transcriptArrival,
  type ViewStep,
  goneWords,
  turnClock,
  turnSpanText,
} from "@/features/chats/model";
import { FileName, PathCode } from "@/features/chats/FileName";
import {
  ChatFilesContext,
  SentLinksContext,
  linkedMessageFiles,
  scopeIsPath,
  splitStepPath,
} from "@/features/chats/files";
import { sentParts } from "@/features/chats/composer-mentions";
import { inView, useKeptOpen } from "@/features/chats/use-kept-open";
import {
  steerCaption,
  steersAwaitingRead,
} from "@/features/chats/steer-caption";
import { TicketNavigation } from "@/features/tickets/navigation";
import { ProjectNavigation } from "@/features/documents/navigation";
import { ImageTiles } from "@/features/chats/ImageTiles";
import { OutputBox } from "@/features/chats/OutputBox";
import { ReceiptRow } from "@/features/chats/ReceiptRow";
import { Arrives } from "@/features/chats/arrivals";
import { formatTime } from "@/lib/format";
import {
  ArrivalsContext,
  ChatPresentationVisible,
  useArrivals,
  useChunkStarts,
} from "@/features/chats/use-arrivals";
import { Presence, Appear, Shimmer } from "@/components/ui/motion";
import {
  anchorGroup,
  ReadingContext,
  useReading,
  type Reading,
} from "@/features/chats/use-transcript-scroll";
import { useNow } from "@/features/chats/use-now";
import { stretchWords } from "@/features/chats/stretch";
import {
  ChatSearchContext,
  useChatSearchMarks,
} from "@/features/chats/use-chat-search";
import {
  isContextInjectionStep,
  STEP_TOOL_SEARCH_PREFIX,
  visibleStepCount,
  type ChatSearchMatch,
} from "@/features/chats/chat-transcript-tools";
import { SubAgentRow } from "@/features/chats/SubAgentRow";
import { SubAgentGroup } from "@/features/chats/SubAgentGroup";
import {
  InSubAgent,
  SubAgentsContext,
} from "@/features/chats/sub-agent-context";
import { agentBranches } from "@/features/chats/sub-agents";

/**
 * Opens a sub-agent's view by id, from the part that names it. `opener` is that
 * part's `data-sub-agent` value: going back returns focus to it.
 */
export type ShowSubAgent = (agent: string, opener: string) => void;

/** What transcript items can ask of the Chat that owns them. Keep the object stable. */
export type TranscriptActions = {
  saveAsDocument: (response: ViewResponse) => void;
  /** Saves a plan its turn left unfinished, as a checklist. */
  savePlan: (plan: ItemOf<"plan">) => void;
  /** Opens a file the turn changed; rejects with the reason it could not. */
  openFile: (path: string) => Promise<void>;
  /** Opens a sub-agent's view from the row (`origin`) that asked; focus returns there. */
  openSubAgent?: (item: ItemOf<"sub_agent">, origin: HTMLElement) => void;
  /** Opens a sub-agent from a line that names it ("Started by ... · Title"). */
  showSubAgent?: ShowSubAgent;
  exportAttachment: (file: ChatAttachment) => Promise<void>;
  openPreview?: OpenChatFile;
  /** Offered under a text message that was never sent; absent where the Chat
   * takes no new messages. */
  sendAgain?: (queuedId: string) => void;
  editAgain?: (queuedId: string) => void;
};

const noop = () => {};
const EMPTY_TRANSCRIPT_REQUESTS: readonly TranscriptItem[] = [];
const EMPTY_STRING_SET: ReadonlySet<string> = new Set();
const EMPTY_QUEUE: ChatState["queue"] = [];

const DELIVERY_CAPTION = {
  // Saved here is not the same as received there.
  sending: "Sending…",
  delivered: "",
  not_sent: "Not sent",
  uncertain: "Not confirmed",
  set_aside: "Not confirmed · set aside",
} as const;

/**
 * What a sent message asks of its Chat. `opening`: the session is opening, its
 * working line says "Starting…", so a message's own "Sending…" is not said too
 * (LIVE-6, one status row). `waiting`: steers the harness has taken and not
 * yet acted on, which say when they will be read.
 */
const UserMessageContext = createContext<{
  opening: boolean;
  waiting: ReadonlySet<string>;
  harness: string;
  interruptsTools: boolean;
  /** The Whiteboard notes each message shared. */
  notes?: ReadonlyMap<string, ChatSharedNotes["notes"]> | undefined;
  /** What each message carried from a Design. */
  designs?: ReadonlyMap<string, DesignSentLine> | undefined;
  /** What an unsent message's actions depend on. */
  chat?: Pick<ChatState, "queue" | "activity" | "steering">;
  editable?: ReadonlySet<string>;
  onEditMessage?: (item: ItemOf<"user">) => void;
}>({
  opening: false,
  waiting: new Set(),
  harness: "",
  interruptsTools: false,
});

/** A record a sent message mentions: a link, or its name and "(in Trash)". */
function SentMention({
  record,
  text,
  trashed,
}: {
  record: LinkedRecord;
  text: string;
  trashed: boolean;
}) {
  const openTicket = useContext(TicketNavigation);
  const openDocument = useContext(DocumentNavigation);
  const openPlan = useContext(PlanNavigation);
  const openProject = useContext(ProjectNavigation);
  const ticket = record.kind === "ticket";
  if (trashed)
    return (
      <>
        {ticket ? <RecordLink gone reference={text} /> : text}
        {goneWords("trashed")}
      </>
    );
  const open = () => {
    switch (record.kind) {
      case "ticket":
        return openTicket?.(record.reference);
      case "project":
        return openProject?.(record.id);
      case "plan":
        return openPlan?.(record.id);
      case "document":
        return openDocument?.(record.id);
    }
  };
  return ticket ? (
    <RecordChipMenu
      label={`${text} actions`}
      reference={text}
      markdown={`[${text}](ticketd://ticket/${text})`}
      onOpen={open}
    >
      <RecordLink reference={text} onClick={open} />
    </RecordChipMenu>
  ) : (
    <RecordLink onClick={open}>{text}</RecordLink>
  );
}

function SentPlainText({
  text,
  onOpen,
}: {
  text: string;
  onOpen?: FileLineOpenHandler | undefined;
}) {
  const segments = text.split(/(`[^`\n]+`)/g);
  return (
    <>
      {segments.map((segment, index) => {
        if (
          segment.length >= 3 &&
          segment.startsWith("`") &&
          segment.endsWith("`")
        ) {
          return (
            <InlineCodeChip
              key={index}
              text={segment.slice(1, -1)}
              onOpen={onOpen}
            />
          );
        }
        return <FileLineText key={index} text={segment} onOpen={onOpen} />;
      })}
    </>
  );
}

/** A sent message's own words: its quotes as quotes, its mentions as links. */
const SentText = memo(function SentText({ text }: { text: string }) {
  const { links, trashed } = useContext(SentLinksContext);
  const { preview, open } = useContext(ChatFilesContext);
  const openFileLine = useCallback<FileLineOpenHandler>(
    (path, line, opener, event) => {
      if (preview) openFileLineTarget(path, line, preview, opener, event);
      else if (open) void open(path);
    },
    [preview, open],
  );
  const fileLineHandler = preview || open ? openFileLine : undefined;
  const { quotes, parts } = sentParts(text, links);
  return (
    <>
      {quotes.map((quote, index) => (
        <blockquote key={index} className="chat-quote">
          <span className="chat-quote-source">{quote.source}</span>
          <span className="chat-quote-text">{quote.text}</span>
        </blockquote>
      ))}
      {parts.map((part, index) =>
        part.record ? (
          <SentMention
            key={index}
            record={part.record}
            text={part.text}
            trashed={trashed.includes(part.record.id)}
          />
        ) : (
          <SentPlainText
            key={index}
            text={part.text}
            onOpen={fileLineHandler}
          />
        ),
      )}
    </>
  );
});

export function SentAttachment({
  file,
  variant = "secondary",
  exportAttachment,
}: {
  file: ChatAttachment;
  variant?: "secondary" | "ghost";
  exportAttachment: TranscriptActions["exportAttachment"];
}) {
  const [save, setSave] = useState<
    { status: "saving" } | { status: "failed"; message: string } | null
  >(null);
  const errorId = useId();
  return (
    <li className="flex max-w-full min-w-0 flex-col items-end">
      <Button
        variant={variant}
        size="xs"
        aria-label={`Save ${file.name}`}
        aria-describedby={save?.status === "failed" ? errorId : undefined}
        disabled={save?.status === "saving"}
        onClick={() => {
          setSave({ status: "saving" });
          void exportAttachment(file).then(
            () => setSave(null),
            (error: unknown) =>
              setSave({
                status: "failed",
                message: failureText(error, `save “${file.name}”`),
              }),
          );
        }}
      >
        <Download aria-hidden /> <span className="truncate">{file.name}</span>
      </Button>
      {save?.status === "failed" && (
        <p id={errorId} role="alert" className="chat-caption wrap-anywhere">
          {save.message}
        </p>
      )}
    </li>
  );
}

type ClampObserverEntry = {
  clampLines: number;
  onResult: (long: boolean) => void;
};

const clampEntries = new Map<HTMLElement, ClampObserverEntry>();
let clampObserver: ResizeObserver | null = null;
let clampObserverCtor: typeof ResizeObserver | null = null;

function measureClampedBatch(targets: Iterable<HTMLElement>) {
  const needsUnclamp: Array<{
    box: HTMLElement;
    entry: ClampObserverEntry;
    line: number;
    clientHeight: number;
    clamped: string | null;
    full: number;
  }> = [];

  for (const box of targets) {
    const entry = clampEntries.get(box);
    if (!entry) continue;
    const style = getComputedStyle(box);
    const line = parseFloat(style.lineHeight);
    const clientHeight = box.clientHeight;
    if (
      line > 0 &&
      clientHeight > 0 &&
      clientHeight < (entry.clampLines - 0.5) * line &&
      box.scrollHeight <= clientHeight + 2
    ) {
      entry.onResult(Math.round(clientHeight / line) > entry.clampLines);
      continue;
    }
    needsUnclamp.push({
      box,
      entry,
      line,
      clientHeight,
      clamped: box.getAttribute("data-clamped"),
      full: 0,
    });
  }

  if (needsUnclamp.length === 0) return;

  // Phase 1: remove data-clamped from all boxes needing unclamped measurement.
  for (const item of needsUnclamp) {
    item.box.removeAttribute("data-clamped");
  }
  // Phase 2: read scrollHeight for all boxes in one layout pass.
  for (const item of needsUnclamp) {
    item.full = item.box.scrollHeight;
  }
  // Phase 3: restore data-clamped on all boxes.
  for (const item of needsUnclamp) {
    if (item.clamped !== null) {
      item.box.setAttribute("data-clamped", item.clamped);
    }
  }
  for (const item of needsUnclamp) {
    const lines =
      item.line > 0
        ? Math.round(item.full / item.line)
        : item.full > item.clientHeight + 1
          ? Infinity
          : 1;
    item.entry.onResult(lines > item.entry.clampLines);
  }
}

function observeClampedBox(
  box: HTMLElement,
  clampLines: number,
  onResult: (long: boolean) => void,
): (() => void) | undefined {
  if (typeof ResizeObserver === "undefined") return undefined;
  if (!clampObserver || clampObserverCtor !== ResizeObserver) {
    clampObserver?.disconnect();
    clampObserverCtor = ResizeObserver;
    clampObserver = new ResizeObserver((entries) => {
      if (entries.length === 0) {
        measureClampedBatch(clampEntries.keys());
        return;
      }
      const targets: HTMLElement[] = [];
      for (const entry of entries) {
        if (entry.target instanceof HTMLElement) targets.push(entry.target);
      }
      measureClampedBatch(targets);
    });
    for (const existing of clampEntries.keys()) {
      clampObserver.observe(existing);
    }
  }
  clampEntries.set(box, { clampLines, onResult });
  clampObserver.observe(box);
  return () => {
    clampEntries.delete(box);
    clampObserver?.unobserve(box);
    if (clampEntries.size === 0) {
      clampObserver?.disconnect();
      clampObserver = null;
      clampObserverCtor = null;
    }
  };
}

/**
 * Your message, exactly as sent, on the right. Past four lines it folds behind
 * Show more. Copy shows beside it on hover or focus; the turn's time is on its
 * work line.
 */
function UserMessage({
  item,
  actions: { exportAttachment, sendAgain, editAgain },
}: {
  item: ItemOf<"user">;
  actions: TranscriptActions;
}) {
  const {
    opening,
    waiting,
    harness,
    interruptsTools,
    chat,
    editable,
    onEditMessage,
    notes,
    designs,
  } = useContext(UserMessageContext);
  const canEdit = Boolean(
    !item.steer && editable?.has(item.id) && onEditMessage,
  );
  const shared = notes?.get(item.id);
  const handoff = useContext(HandoverTranscriptContext)?.sentWith.get(item.id);
  const design = designs?.get(item.id);
  const asked = useAskedAgent(item.id);
  const { homeAgent, paused } = useAgentChat();
  const named = asked && asked.id !== homeAgent?.id ? asked : undefined;
  const canSendNow = useCanSendQueued(chat);
  // An unsent message is still in the queue: its actions act on it there, so
  // nothing is ever sent twice.
  const queued =
    item.delivery === "not_sent"
      ? chat?.queue.find((each) => each.id === item.id)
      : undefined;
  const { chatId, preview } = useContext(ChatFilesContext);
  const messageFiles: TabTarget[] = [
    ...(item.images ?? []).map(
      (image) =>
        ({
          kind: "attachment",
          title: image.display_name,
          target: { id: image.id, initial: image },
        }) as const,
    ),
    ...(item.attachments ?? []).map(
      (file) => ({ kind: "sent", title: file.name, file }) as const,
    ),
  ];
  const openFile: OpenChatFile = (target, opener) =>
    preview?.(target, opener, messageFiles);
  // A paused discussion's card says what became of the message.
  const caption =
    paused || (opening && item.delivery === "sending")
      ? ""
      : waiting.has(item.id)
        ? steerCaption(harness, interruptsTools)
        : // The mark of a handoff that was set aside says it already.
          item.handoff?.set_aside
          ? ""
          : DELIVERY_CAPTION[item.delivery];
  const text = useRef<HTMLDivElement>(null);
  const [long, setLong] = useState(false);
  const [more, setMore] = useState(false);
  const found = useContext(ChatSearchContext)?.active?.anchor === item.id;
  // Measured again whenever the message's width changes: a pane narrowed after
  // the message was shown clamps it, and then it needs Show more. Decided by
  // rendered lines, not pixels: a mention chip overflows its line by 2px and
  // made one-line messages offer Show more (CH-31).
  useLayoutEffect(() => {
    const box = text.current;
    if (!box || more) return;
    setLong(renderedLines(box, 8) > 8);
    return observeClampedBox(box, 8, setLong);
  }, [item.text, more]);
  return (
    <div className="chat-you-part">
      <Arrives id={item.id} className="flex flex-col items-end">
        {item.images &&
          item.images.length > 0 &&
          (preview ? (
            <ChatWorkspaceImages images={item.images} onOpen={openFile} />
          ) : (
            <ImageTiles images={item.images} />
          ))}
        {item.handoff?.set_aside && (
          <SetAsideDivider to={item.handoff.to} at={item.at} />
        )}
        {named && !item.text && <MessageRecipient agent={named} />}
        {item.text && (
          <div className="chat-you-box">
            <div className="chat-you">
              {named && <MessageRecipient agent={named} />}
              <div
                ref={text}
                data-chat-search={item.id}
                data-clamped={more || found ? undefined : ""}
              >
                <span className="sr-only">You: </span>
                <SentText text={item.text} />
              </div>
              {asked && !handoff && (
                <MessageReferenceList messageId={item.id} />
              )}
            </div>
            <div className="chat-you-actions">
              {canEdit && onEditMessage && (
                <IconButton
                  type="button"
                  variant="ghost"
                  size="icon-compact"
                  label="Edit message"
                  onClick={() => onEditMessage(item)}
                >
                  <Pencil aria-hidden />
                </IconButton>
              )}
              {/* One copy confirmation everywhere: the shared CopyButton (CH-51). */}
              <CopyButton text={item.text} label="Copy message" />
            </div>
          </div>
        )}
        {design && <SentDesign design={design} />}
        {shared && <SentNotes notes={shared} />}
        {handoff && <SentAlong {...handoff} />}
        {!item.text && canEdit && onEditMessage && (
          <div className="chat-you-actions chat-you-actions-alone">
            <IconButton
              type="button"
              variant="ghost"
              size="icon-compact"
              label="Edit message"
              onClick={() => onEditMessage(item)}
            >
              <Pencil aria-hidden />
            </IconButton>
          </div>
        )}
        {!!item.attachments?.length &&
          (preview && chatId ? (
            <ChatSentAttachments
              chatId={chatId}
              files={item.attachments}
              onOpen={openFile}
            />
          ) : (
            <ul
              className="flex max-w-full flex-wrap justify-end gap-1"
              aria-label="Sent attachments"
            >
              {item.attachments.map((file) => (
                <SentAttachment
                  key={file.id}
                  file={file}
                  exportAttachment={exportAttachment}
                />
              ))}
            </ul>
          ))}
        {long && (
          <button
            type="button"
            data-chat-you-more=""
            aria-expanded={more}
            onClick={() => setMore(!more)}
          >
            {more ? "Show less" : "Show more"}
          </button>
        )}
        {caption && (
          <div className="chat-caption">
            {caption}
            {chat &&
              queued &&
              !queued.editing &&
              !queued.from_design &&
              sendAgain &&
              editAgain &&
              !item.images?.length &&
              !item.attachments?.length && (
                <span className="chat-caption-actions">
                  <span aria-hidden>·</span>
                  {canSendNow(queued) && (
                    <button type="button" onClick={() => sendAgain(queued.id)}>
                      Send again
                    </button>
                  )}
                  <button type="button" onClick={() => editAgain(queued.id)}>
                    Edit
                  </button>
                </span>
              )}
          </div>
        )}
        {item.note && <NoteCaption note={item.note} />}
      </Arrives>
    </div>
  );
}

/** A response's text. Its actions belong to the turn's end (ReplyActions). */
const Response = memo(function Response({
  item,
  harness,
  onSave,
  showAuthor = true,
  artifactCards,
}: {
  item: ItemOf<"response">;
  harness: string;
  /** Set on a turn's final response: its menu offers Save as Document. */
  onSave?: ((item: ItemOf<"response">) => void) | undefined;
  /** False when the turn's summary line already displays the harness/agent name. */
  showAuthor?: boolean;
  artifactCards?: boolean;
}) {
  // Streamed text fades in chunk by chunk as it arrives; no typewriter.
  const visible = useContext(ChatPresentationVisible);
  const subAgent = useContext(InSubAgent);
  const chunkStarts = useChunkStarts(
    item.text,
    item.state === "streaming",
    visible,
  );
  return (
    <div className="chat-turn">
      <Arrives id={item.id} className="flex flex-col">
        <ResponseMenu item={item} onSave={onSave}>
          {showAuthor && !subAgent && (
            <span className="chat-reply-author">{harness}</span>
          )}
          <TranscriptMarkdown
            source={item.text}
            chunkStarts={chunkStarts}
            artifactCards={artifactCards}
          />
        </ResponseMenu>
        {item.state === "partial" && (
          <p className="chat-fine">
            Incomplete. ticketd closed before the rest of this response was
            saved.
          </p>
        )}
      </Arrives>
    </div>
  );
});

const ChatQuoteContext = createContext<{
  chatId: string;
  source: string;
} | null>(null);

/**
 * The right-click menu of a response (design: Copy response, Save as Document,
 * Add to chat). On a code block it leads with Copy code. Add to chat quotes the
 * whole response: a right-click on selected text opens the selection menu
 * instead, so ⌘L never applies here.
 */
function ResponseMenu({
  item,
  onSave,
  children,
}: {
  item: ItemOf<"response">;
  onSave: ((item: ItemOf<"response">) => void) | undefined;
  children: ReactNode;
}) {
  const { chatId } = useContext(ChatFilesContext);
  const quoteTarget = useContext(ChatQuoteContext);
  const copy = useCopyText();
  // The code block the right-click landed on, read before the menu opens.
  const [code, setCode] = useState<string | null>(null);
  const source = (
    <div
      className="chat-ai"
      data-chat-search={item.id}
      {...chatSource("Chat response", null)}
      onContextMenuCapture={(event: MouseEvent<HTMLElement>) => {
        const block =
          event.target instanceof Element
            ? event.target.closest(".markdown-code-block pre")
            : null;
        setCode(block ? block.textContent : null);
      }}
    >
      {children}
    </div>
  );
  if (item.state !== "complete") return source;
  return (
    <ContextMenuTarget
      label="Response actions"
      ring="card"
      menu={() => {
        return (
          <>
            {code !== null && (
              <>
                <ContextMenuItem onSelect={() => copy("code", code)}>
                  <Copy aria-hidden /> Copy code
                </ContextMenuItem>
                <ContextMenuSeparator />
              </>
            )}
            <ContextMenuItem onSelect={() => copy("response", item.text)}>
              <Copy aria-hidden /> Copy response
            </ContextMenuItem>
            {onSave && (
              <ContextMenuItem onSelect={() => onSave(item)}>
                <FilePlus2 aria-hidden /> Save as Document
              </ContextMenuItem>
            )}
            <ContextMenuItem
              onSelect={() =>
                addQuote(quoteTarget?.chatId ?? chatId ?? NEW_CHAT, {
                  source: "Chat response",
                  text: item.text,
                  record: null,
                })
              }
            >
              <MessageSquarePlus aria-hidden /> Add to chat
            </ContextMenuItem>
          </>
        );
      }}
    >
      {source}
    </ContextMenuTarget>
  );
}

/** The action row belongs to the final response. Progress notes have no actions. */

function ReplyActions({
  item,
  readOnly,
  actions,
  latest = true,
}: {
  item: ViewResponse;
  readOnly: boolean;
  actions: TranscriptActions;
  /** Only the newest answer keeps actions always visible; older ones reveal on hover, focus, or touch. */
  latest?: boolean;
}) {
  const quoteTarget = useContext(ChatQuoteContext);
  const subAgent = useContext(InSubAgent);
  const agent = useAgentChat();
  const beside = useContext(BoardChatContext);
  if (subAgent || item.state !== "complete") return null;
  const quote =
    !readOnly && quoteTarget
      ? () =>
          addQuote(quoteTarget.chatId, {
            source: quoteTarget.source,
            text: item.text.trim(),
            record: null,
          })
      : undefined;
  // An Agent's own Chat keeps an answer's actions behind one control.
  if (agent.discussion || agent.homeAgent) {
    const { results } = agent;
    const menu = (
      <AgentReplyMenu
        text={item.text}
        onSave={readOnly ? undefined : () => actions.saveAsDocument(item)}
        onQuote={quote}
      />
    );
    return results?.answerId === item.id ? (
      <AgentResults
        discussionId={results.discussionId}
        conclusion={item.text}
        readOnly={readOnly}
        onReview={results.open}
        onOpenTicket={results.openTicket}
      >
        {menu}
      </AgentResults>
    ) : (
      menu
    );
  }
  return (
    <div className="turn-actions-bar" data-quiet={latest ? undefined : ""}>
      <CopyButton text={item.text} label="Copy response" />
      {beside && (
        <Button
          variant="ghost"
          size="compact-caption"
          onClick={() => beside.keep(item.text)}
        >
          <DesktopIcon name="Note" size={12} /> Save as note
        </Button>
      )}
      {!readOnly && (
        <IconButton
          label="Save as Document"
          onClick={() => actions.saveAsDocument(item)}
        >
          <FilePlus2 aria-hidden />
        </IconButton>
      )}
      {quote && (
        <IconButton label="Quote" onClick={quote}>
          <MessageSquare aria-hidden />
        </IconButton>
      )}
    </div>
  );
}

/** A Project, Document or Plan linked to the Chat, by its title. */
function useRecordName(): RecordName {
  const { links } = useContext(SentLinksContext);
  return useMemo(() => recordNamer(links), [links]);
}

/** One neutral icon per step kind; the verb carries the meaning. */
const STEP_ICONS: Record<Step["kind"], LucideIcon> = {
  read: Eye,
  search: Search,
  edit: Pencil,
  create: SquarePlus,
  delete: Trash2,
  run: Terminal,
  web: Globe,
  other: Wrench,
};

/**
 * A command that only calls ticketd reads as what it does, so its icon is
 * its first verb's, not the terminal's: "Read T-12" takes the eye (CH-29).
 */
const TICKETD_ICONS: Record<TicketdCall["verb"], LucideIcon> = {
  read: Eye,
  list: Eye,
  search: Search,
  create: SquarePlus,
  add: SquarePlus,
  change: Pencil,
  set: Pencil,
  move: Pencil,
  restore: Pencil,
  tag: Pencil,
  untag: Pencil,
  post: MessageSquareText,
  comment: MessageSquareText,
  run: Terminal,
};

/** Whether a step's targets are files that can still be opened. */
const opensFiles = (step: ViewStep) =>
  (step.kind === "read" && step.variant !== "list") ||
  step.kind === "edit" ||
  step.kind === "create";

const readHasPicture = (step: ViewStep) =>
  step.kind === "read" &&
  step.pictures?.some((picture) => picture.kind === "opened_image");

function webCitationHost(text: string): string | null {
  try {
    const parsed = new URL(text);
    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
      return null;
    }
    return parsed.hostname.replace(/^www\./, "") || text;
  } catch {
    return null;
  }
}

/** An opened step shows its command, diff hunk, web citations, or targets alongside any tool output. */
function StepDetail({
  id,
  step,
  harness,
  toolNameSearchAnchor,
}: {
  id: string;
  step: ViewStep;
  harness: string;
  toolNameSearchAnchor?: string | undefined;
}) {
  const client = useChatClient();
  const webLink = useWebLinkNavigation();
  const targets = step.targets ?? [];
  // Opened, a command shows exactly what ran.
  const command = step.kind === "run" ? step.command : undefined;
  const {
    chatId,
    folderPath,
    output: readOutput,
    preview,
  } = useContext(ChatFilesContext);
  const { detail } = stepWords(step, undefined, folderPath);
  const [failure, setFailure] = useState("");
  const files = opensFiles(step) || (step.explored?.files.length ?? 0) > 0;
  const diff = step.kind === "edit" || step.kind === "create";
  // The targets of these are folders and files: the folder muted, the name in ink.
  const pathKind =
    (step.kind === "read" && step.variant === "list") || step.kind === "delete";
  // A step carries only its output's end; opened, it reads the whole of it.
  const toolId = step.full_output?.tool_id;
  const [whole, setWhole] = useState<{ toolId: string; text: string }>();
  const primaryDiffPath = diff ? targets[0]?.text : undefined;
  const [diffPreview, setDiffPreview] = useState<{
    path: string;
    diff: ChatFileDiff;
  }>();
  useEffect(() => {
    if (!toolId || !readOutput) return;
    let current = true;
    readOutput(toolId).then(
      (text) => current && text !== null && setWhole({ toolId, text }),
      // The end it has stays shown.
      () => {},
    );
    return () => {
      current = false;
    };
  }, [toolId, readOutput]);
  useEffect(() => {
    if (!chatId || !preview || !primaryDiffPath) return;
    let current = true;
    client.fileDiff(chatId, primaryDiffPath, step.toolId).then(
      (loaded) =>
        current && setDiffPreview({ path: primaryDiffPath, diff: loaded }),
      (reason: unknown) =>
        current && setFailure(failureText(reason, "load the diff")),
    );
    return () => {
      current = false;
    };
  }, [client, chatId, preview, primaryDiffPath, step.toolId]);
  const matchedDiff =
    diffPreview && diffPreview.path === primaryDiffPath
      ? diffPreview.diff
      : null;
  const loadedDiff =
    matchedDiff &&
    !matchedDiff.baseline_missing &&
    !matchedDiff.binary &&
    matchedDiff.hunks.length > 0
      ? matchedDiff
      : null;
  const diffNote = matchedDiff?.baseline_missing
    ? "No previous version is available for this diff."
    : matchedDiff?.binary
      ? "Binary file changed."
      : null;
  const listedTargets =
    loadedDiff && primaryDiffPath && preview
      ? targets.filter((target) => target.text !== primaryDiffPath)
      : targets;
  const output = whole && whole.toolId === toolId ? whole.text : step.output;
  return (
    <div className="chat-steplist" data-step-detail="" id={id}>
      {command ? (
        <OutputBox
          id={`${id}-output`}
          command={command}
          output={output}
          details={detail}
          onOpen={
            preview &&
            ((content, opener) =>
              preview(
                {
                  kind: "output",
                  id: step.sourceKeys?.[0] ?? toolId ?? id,
                  title: command.split("\n", 1)[0] || "Command output",
                  output: content,
                  ...(toolId && output === step.output && { toolId }),
                },
                opener,
              ))
          }
        />
      ) : step.kind === "web" && targets.length > 0 ? (
        <div className="web-sources-strip" role="list" aria-label="Sources">
          {targets.map((target, index) => {
            const host = webCitationHost(target.text);
            const label = target.scope || host || target.text;
            if (host) {
              return (
                <button
                  key={index}
                  type="button"
                  role="listitem"
                  className="web-source-pill"
                  onClick={(event) => {
                    if (isHttpWebUrl(target.text)) {
                      webLink.openWebLink(target.text, {
                        event,
                        isAgentMessage: true,
                      });
                    }
                  }}
                >
                  <ExternalLink size={12} aria-hidden />
                  <span>{label}</span>
                  <span className="web-source-domain">{host}</span>
                </button>
              );
            }
            return (
              <span key={index} role="listitem" className="web-source-pill">
                <Globe size={12} aria-hidden />
                <span>{label}</span>
                {target.scope && target.scope !== label && (
                  <span className="web-source-domain">{target.scope}</span>
                )}
              </span>
            );
          })}
        </div>
      ) : (
        <>
          {loadedDiff && primaryDiffPath && preview && (
            <div className="step-detail-box">
              <div className="step-detail-head">
                <FileName
                  path={primaryDiffPath}
                  onFailed={setFailure}
                  diff
                  toolId={step.toolId}
                  turnId={step.turnId}
                  owner={step.owner}
                />
                <Button
                  type="button"
                  variant="ghost"
                  size="compact-caption"
                  onClick={(event) =>
                    preview(
                      {
                        kind: "diff",
                        title: splitStepPath(primaryDiffPath).name,
                        path: primaryDiffPath,
                        ...(step.toolId !== undefined && {
                          toolId: step.toolId,
                        }),
                      },
                      event.currentTarget,
                    )
                  }
                >
                  Open full diff →
                </Button>
              </div>
              <div className="step-inline-diff">
                <InlineDiffView
                  diff={loadedDiff}
                  showFileHeaders={false}
                  variant="chat"
                />
              </div>
            </div>
          )}
          {diffNote && <p className="chat-fine">{diffNote}</p>}
          {step.explored ? (
            <ul>
              {step.explored.files.map((target, index) => (
                <li key={`file-${index}`}>
                  {files ? (
                    <FileName
                      path={target.text}
                      onFailed={setFailure}
                      diff={diff}
                      toolId={step.toolId}
                      turnId={step.turnId}
                      owner={step.owner}
                    />
                  ) : (
                    <PathCode path={target.text} nameOnly />
                  )}
                  {target.lines && <small>{targetLines(target)}</small>}
                </li>
              ))}
              {step.explored.searches.map((target, index) => (
                <li key={`search-${index}`}>
                  Searched for <code>{target.text}</code>
                  {target.scope && (
                    <>
                      {" "}
                      in{" "}
                      {scopeIsPath(target.scope) ? (
                        <PathCode path={target.scope} />
                      ) : (
                        <code>{target.scope}</code>
                      )}
                    </>
                  )}
                </li>
              ))}
            </ul>
          ) : (
            (listedTargets.length > 2 ||
              ((step.omitted_files ||
                (preview && (diff || readHasPicture(step)))) &&
                listedTargets.length > 0)) && (
              <ul>
                {listedTargets.map((target, index) => (
                  <li key={index}>
                    {files ? (
                      <FileName
                        path={target.text}
                        onFailed={setFailure}
                        diff={diff}
                        toolId={step.toolId}
                        turnId={step.turnId}
                        owner={step.owner}
                      />
                    ) : pathKind ? (
                      <PathCode
                        path={target.text}
                        nameOnly={
                          step.kind !== "read" || step.variant !== "list"
                        }
                      />
                    ) : (
                      <code>{target.text}</code>
                    )}
                    {target.scope && (
                      <>
                        {" "}
                        in{" "}
                        {scopeIsPath(target.scope) ? (
                          <PathCode path={target.scope} />
                        ) : (
                          <code>{target.scope}</code>
                        )}
                      </>
                    )}
                    {target.lines && <small>{targetLines(target)}</small>}
                  </li>
                ))}
              </ul>
            )
          )}
          {step.kind === "other" && step.description && (
            <code data-chat-search={toolNameSearchAnchor}>{step.target}</code>
          )}
          {output && <pre className="chat-out">{plainOutput(output)}</pre>}
        </>
      )}
      {failure && (
        <p className="chat-fine" role="alert">
          {failure}
        </p>
      )}
      {!command && detail && <p className="chat-fine">{detail}</p>}
      {step.result && <p className="chat-fine">{step.result}</p>}
      {step.truncated && (
        <p className="chat-fine">
          Truncated: ticketd keeps the last{" "}
          {binarySize(step.truncated.kept_bytes)} of{" "}
          {binarySize(step.truncated.total_bytes)}. {harness} saw all of it.
        </p>
      )}
    </div>
  );
}

/** One 28px line: `[icon] words`, then a chevron when it opens. */
export function RowLine({
  icon,
  line,
  children,
}: {
  icon?: ReactNode;
  /** A command, or a row that names files or patterns: one line, the names cut with an ellipsis. */
  line?: boolean;
  children: ReactNode;
}) {
  return (
    <>
      <span className="chat-row-icon" aria-hidden="true">
        {icon}
      </span>
      <span className="chat-step-words" data-line={line ? "" : undefined}>
        {children}
      </span>
    </>
  );
}

/**
 * One step: `[icon] Verb target · suffix`. While it runs, and the view is live
 * rather than replaying history, the spinner takes the icon's slot and a clock
 * counts from the host's start time. `decision` is the answered approval the step
 * waited on, shown as its tooltip and description.
 */
export const StepRow = memo(function StepRow({
  step,
  harness,
  decision,
  live,
  check,
  seen,
}: {
  step: ViewStep;
  harness: string;
  decision?: string | undefined;
  live: boolean;
  check?: { result: string; failed: boolean };
  seen?: string | undefined;
}) {
  const [manuallyOpen, setOpen] = useState(check?.failed ?? false);
  const search = useContext(ChatSearchContext);
  const activeMatch = search?.active;
  const source = step.sourceKeys?.[0];
  const toolNameMatch =
    !check &&
    source !== undefined &&
    activeMatch?.anchor === STEP_TOOL_SEARCH_PREFIX + source
      ? activeMatch
      : undefined;
  const matchKey = toolNameMatch
    ? JSON.stringify([
        search?.query,
        toolNameMatch.anchor,
        toolNameMatch.occurrence,
      ])
    : undefined;
  const [dismissedMatchKey, setDismissedMatchKey] = useState<string>();
  if (dismissedMatchKey && dismissedMatchKey !== matchKey) {
    setDismissedMatchKey(undefined);
  }
  const open =
    manuallyOpen || Boolean(matchKey && matchKey !== dismissedMatchKey);
  const reading = useReading();
  const id = useId();
  const described = useId();
  const call = step.kind === "run" ? step.ticketd?.[0] : undefined;
  const connectorNames = useContext(ConnectorNamesContext);
  // The host knows a plugin's connector by its id only.
  const service =
    call?.connector?.startsWith("plugin:") &&
    serviceName(call.connector, connectorNames);
  const namedStep =
    service && call && step.ticketd
      ? {
          ...step,
          ticketd: [
            {
              ...call,
              words: [...call.words.slice(0, -1), { text: service }],
            },
            ...step.ticketd.slice(1),
          ],
        }
      : step;
  const {
    chatId,
    folderPath,
    preview: openFile,
  } = useContext(ChatFilesContext);
  const words = stepWords(namedStep, useRecordName(), folderPath, check);
  const running = live && step.state === "running";
  // MOTION-8: a step that finishes in view starts at its running verb's width,
  // then eases to its own, so the name after it neither jumps nor leaves a gap.
  const verb = useRef<HTMLSpanElement>(null);
  const [verbWidth, setVerbWidth] = useState<number>();
  const [eased, setEased] = useState(false);
  const verbText = words.parts[0]?.text;
  useLayoutEffect(() => {
    if (running && verb.current) {
      setVerbWidth(verb.current.offsetWidth);
      setEased(false);
    }
  }, [running, verbText]);
  useEffect(() => {
    if (running || verbWidth === undefined || eased) return;
    const frame = requestAnimationFrame(() => setEased(true));
    return () => cancelAnimationFrame(frame);
  }, [running, verbWidth, eased]);
  const now = useNow(running && Boolean(step.started_at));
  const started = step.started_at ? Date.parse(step.started_at) : NaN;
  const hasAccount =
    step.kind === "run" && Boolean(step.description) && !step.ticketd?.length;
  const elapsed = running ? now - started : (step.duration_ms ?? 0);
  const clock =
    elapsed >= 1000 && (running || hasAccount) ? duration(elapsed) : undefined;
  const [failure, setFailure] = useState("");
  // The first step of the item that started a background task carries its badge.
  const task = useStepTask(
    !check && step.sourceKeys?.[0]?.endsWith(":0") ? step.toolId : undefined,
  );
  const detail =
    !task &&
    (Boolean(step.explored) ||
      (step.kind === "run" && Boolean(step.command)) ||
      (step.kind === "web" && (step.targets?.length ?? 0) > 0) ||
      (Boolean(step.output) &&
        !(readHasPicture(step) && step.output === "[image]")) ||
      Boolean(step.kind === "other" && step.description) ||
      Boolean(call?.receipt && !blockedInSettings(call.receipt.summary)) ||
      (step.targets?.length ?? 0) > 2 ||
      Boolean(step.omitted_files && step.targets?.length) ||
      Boolean(words.detail || step.result || step.truncated));
  const diffExpandable =
    !task &&
    !detail &&
    Boolean(
      openFile &&
      chatId &&
      (step.kind === "edit" || step.kind === "create") &&
      (step.targets?.length ?? 0) > 0,
    );
  // A row that opens is a button already, so its names cannot be buttons too.
  const files = !detail && opensFiles(step) ? (step.targets ?? []) : [];
  // A step that started a background task wears its kind's icon: Shell, Monitor, Long-running.
  const Icon = task
    ? KIND_ICONS[task.kind]
    : call
      ? TICKETD_ICONS[call.verb]
      : STEP_ICONS[step.explored ? "read" : step.kind];
  const anchor = check ? undefined : anchorGroup("step", step.sourceKeys ?? []);
  const failed =
    check?.failed ??
    (step.state === "failed" && !step.retry && !connectorProblem(step));
  const line = (
    <RowLine
      line={
        // The badge sits one 6px gap after the words, as the design's flex row does.
        Boolean(task && openFile) ||
        words.parts.some((part) => part.command) ||
        // A file or a pattern the step named: its row keeps to one line, and the
        // names give way before the verb and the outcome do.
        (!step.ticketd?.length && words.parts.some((part) => part.code))
      }
      icon={
        running ? (
          <Spinner size={12} />
        ) : call?.connector ? (
          <ConnectorMark id={call.connector} />
        ) : (
          <Icon size={16} />
        )
      }
    >
      {words.parts.map((part, index) => {
        const file = part.code
          ? files.findIndex((target) => target.text === part.text)
          : -1;
        if (index === 0 && !part.code)
          return (
            <span
              key={index}
              ref={verb}
              className="chat-step-verb"
              style={
                verbWidth && !running && !hasAccount
                  ? { minWidth: eased ? 0 : verbWidth }
                  : undefined
              }
            >
              {/* A soft light passes over the words of the step that runs. */}
              {running ? <Shimmer>{part.text}</Shimmer> : part.text}
            </span>
          );
        return (
          <Fragment key={index}>
            {index > 0 && part.text !== "," && " "}
            {file >= 0 ? (
              <FileName
                path={part.text}
                onFailed={setFailure}
                diff={
                  step.kind === "edit" ||
                  step.kind === "create" ||
                  step.kind === "delete"
                }
                toolId={step.toolId}
                turnId={step.turnId}
                owner={step.owner}
              />
            ) : part.path ? (
              <PathCode path={part.text} />
            ) : part.command ? (
              <code className="chat-step-command">{part.text}</code>
            ) : part.code ? (
              <code>{part.text}</code>
            ) : (
              part.text
            )}
          </Fragment>
        );
      })}
      {words.suffix ? (
        // The dot and the outcome stay together when a crowded row wraps.
        <span className="chat-step-suffix">
          <span aria-hidden data-chat-search-text>
            {" "}
            ·{" "}
          </span>
          <span
            data-outcome={words.suffix.outcome ? "" : undefined}
            data-test-changed={
              !check && step.retry?.endsWith("after a test changed")
                ? ""
                : undefined
            }
            className={words.suffix.diffstat ? "chat-file-counts" : undefined}
          >
            {words.suffix.text}
          </span>
        </span>
      ) : (
        clock && (
          <span className="chat-step-clock" aria-hidden="true">
            {" "}
            · {clock}
          </span>
        )
      )}
      {task && openFile && (
        <BackgroundTaskBadge
          task={task}
          onOpen={(opener) =>
            openFile(
              {
                kind: "background-task",
                taskId: task.id,
                title: task.title || task.command || "Background task",
              },
              opener,
            )
          }
        />
      )}
      {decision && (
        <span id={described} className="sr-only">
          {decision}
        </span>
      )}
    </RowLine>
  );
  const row = detail ? (
    // A plain row, not a Button: the design draws the whole step line as the target.
    <button
      type="button"
      className="chat-steps"
      data-step-row=""
      data-connector-step={call?.connector ? "" : undefined}
      data-step-account={hasAccount ? "" : undefined}
      data-step-failed={failed ? "" : undefined}
      {...anchor}
      data-seen={seen}
      data-chat-search={check ? undefined : step.sourceKeys?.[0]}
      data-running={running ? "" : undefined}
      aria-expanded={open}
      aria-controls={open ? id : undefined}
      aria-label={words.label}
      aria-describedby={decision ? described : undefined}
      onClick={(event) => {
        reading.keep(event.currentTarget, open ? undefined : id);
        setOpen(!open);
        setDismissedMatchKey(open ? matchKey : undefined);
      }}
    >
      {line}
      {open ? (
        <ChevronDown size={14} className="chat-chevron" aria-hidden />
      ) : (
        <ChevronRight size={14} className="chat-chevron" aria-hidden />
      )}
    </button>
  ) : (
    <div
      className="chat-steps"
      data-step-row=""
      data-connector-step={call?.connector ? "" : undefined}
      data-step-failed={failed ? "" : undefined}
      {...anchor}
      data-seen={seen}
      data-chat-search={check ? undefined : step.sourceKeys?.[0]}
      data-running={running ? "" : undefined}
      // A row carrying a decision takes focus, so its tooltip shows from the keyboard.
      tabIndex={decision ? 0 : undefined}
      aria-describedby={decision ? described : undefined}
    >
      {line}
      {diffExpandable && (
        <button
          type="button"
          className="chat-step-inline-toggle"
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          aria-label={`Preview ${words.label}`}
          onClick={(event) => {
            reading.keep(event.currentTarget, open ? undefined : id);
            setOpen(!open);
          }}
        >
          {open ? (
            <ChevronDown size={14} className="chat-chevron" aria-hidden />
          ) : (
            <ChevronRight size={14} className="chat-chevron" aria-hidden />
          )}
        </button>
      )}
    </div>
  );
  return (
    <>
      <Tooltip content={decision} side="right">
        {row}
      </Tooltip>
      {!!step.pictures?.length && <StepPictures pictures={step.pictures} />}
      {failure && (
        <p className="chat-fine chat-step-alert" role="alert">
          {failure}
        </p>
      )}
      {open &&
        (detail || diffExpandable) &&
        (call?.connector && (call.receipt || step.state !== "done") ? (
          <ConnectorStepDetails id={id} call={call} result={step.result} />
        ) : (
          <StepDetail
            id={id}
            step={namedStep}
            harness={harness}
            toolNameSearchAnchor={toolNameMatch?.anchor}
          />
        ))}
    </>
  );
});

/** A record the agent changed, as a step row: verb first, the reference in mono. */
function RecordStep({
  change,
  anchor,
}: {
  change: RecordChange;
  anchor: string;
}) {
  const openDocument = useContext(DocumentNavigation);
  const openTicket = useContext(TicketNavigation);
  // A reference that opens is a RecordLink; one that is gone is plain (CH-28).
  const ticket = (reference: string) =>
    change.gone || !openTicket ? (
      <RecordLink gone reference={reference} />
    ) : (
      <RecordLink reference={reference} onClick={() => openTicket(reference)} />
    );
  let icon: ReactNode;
  let words: ReactNode;
  switch (change.kind) {
    case "notes_added":
    case "notes_rewritten":
      icon = <DesktopIcon name="Note" size={16} />;
      words = <NoteSentence change={change} />;
      break;
    case "status":
      icon = (
        <StatusIcon
          status={change.to}
          own={change.to_project_status}
          decorative
        />
      );
      words = (
        <>
          Moved {ticket(change.reference)}
          {goneWords(change.gone)} to{" "}
          {change.to_project_status?.name ?? change.to}
        </>
      );
      break;
    case "update":
      icon = <MessageSquareText size={16} />;
      words = (
        <>
          Posted an update on {ticket(change.reference)}
          {goneWords(change.gone)}
        </>
      );
      break;
    case "document":
      icon = <FileText size={16} />;
      // The title is the link, without quotes.
      words = (
        <>
          Created the Document{" "}
          {openDocument && !change.gone ? (
            <RecordLink onClick={() => openDocument(change.document_id)}>
              {change.title}
            </RecordLink>
          ) : (
            <>
              {change.title}
              {goneWords(change.gone)}
            </>
          )}
        </>
      );
      break;
  }
  return (
    <div
      className="chat-steps chat-record-step"
      data-anchor={anchor}
      data-chat-search={anchor}
    >
      <RowLine icon={icon}>{words}</RowLine>
    </div>
  );
}

/**
 * "Answered · Fail open", or "Expired · `npm test`": what expired is a
 * command or path, so it is set in mono as step targets are (CH-30).
 */
function ReceiptWords({ item }: { item: ItemOf<"request"> }) {
  if (item.connector_approval)
    return `${item.outcome ?? "Expired"} · ${item.title}`;
  if (item.state !== "expired" || item.request === "question")
    return receiptLine(item);
  return (
    <>
      Expired · <code className="chat-mono">{item.subject ?? item.title}</code>
    </>
  );
}

/** An answered question or an expired request, in regular weight with no fill. */
function Receipt({ item }: { item: ItemOf<"request"> }) {
  return (
    <div
      className="chat-steps chat-receipt"
      data-anchor={`receipt:${item.id}`}
      data-seen={item.id}
      data-chat-search={`receipt:${item.id}`}
    >
      <RowLine
        icon={
          item.state === "expired" ? <Clock size={16} /> : <Check size={16} />
        }
      >
        <ReceiptWords item={item} />
      </RowLine>
    </div>
  );
}

/** What ticketd says, not the harness: a smaller muted line with a marker. */
function Note({ item }: { item: ItemOf<"marker"> }) {
  return (
    <p
      className="chat-line chat-note"
      data-anchor={`note:${item.id}`}
      data-seen={item.id}
      data-chat-search={item.id}
    >
      <Info size={14} aria-hidden />
      <span>
        <span className="sr-only">ticketd: </span>
        {item.message}
      </span>
    </p>
  );
}

/**
 * The harness's own warnings in a turn (an MCP server that did not start), as one
 * quiet line: "2 Codex warnings". They concern its setup, not the task, so they
 * open only when asked and fold with the turn.
 */
function Warnings({
  items,
  harness,
}: {
  items: ItemOf<"marker">[];
  harness: string;
}) {
  const [open, setOpen] = useState(false);
  const reading = useReading();
  const id = useId();
  const search = useContext(ChatSearchContext);
  const warningsAnchor = items[0] ? `warnings:${items[0].id}` : undefined;
  const shown =
    open ||
    Boolean(
      search?.active &&
      (search.active.anchor === warningsAnchor ||
        items.some((item) => item.id === search.active?.anchor)),
    );
  const n = items.length;
  return (
    <>
      <button
        type="button"
        className="chat-steps chat-warnings"
        {...anchorGroup(
          "warnings",
          items.map((item) => item.id),
        )}
        data-chat-search={warningsAnchor}
        aria-expanded={shown}
        aria-controls={shown ? id : undefined}
        onClick={(event) => {
          reading.keep(event.currentTarget, shown ? undefined : id);
          setOpen(!open);
        }}
      >
        <RowLine icon={<Info size={16} />}>
          {n} {harness} {n === 1 ? "warning" : "warnings"}
        </RowLine>
        {shown ? (
          <ChevronDown size={14} className="chat-chevron" aria-hidden />
        ) : (
          <ChevronRight size={14} className="chat-chevron" aria-hidden />
        )}
      </button>
      {shown && (
        <ul id={id} className="chat-steplist chat-warning-list">
          {items.map((item) => (
            <li key={item.id} data-chat-search={item.id}>
              {item.message}
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

function rowSources(row: TurnRow): readonly string[] {
  const itemId = (key: string) => key.slice(0, key.lastIndexOf(":"));
  switch (row.kind) {
    case "step":
      return (row.step.sourceKeys ?? [row.key]).map(itemId);
    case "record":
      return [itemId(row.key)];
    case "progress":
      return row.item.sourceIds ?? [row.item.id];
    case "warnings":
      return row.items.map((item) => item.id);
    default:
      return [row.item.id];
  }
}

const Row = memo(function Row({
  row,
  harness,
  readOnly,
  actions,
  live,
  hideAuthor = false,
}: {
  row: TurnRow;
  harness: string;
  readOnly: boolean;
  actions: TranscriptActions;
  live: boolean;
  hideAuthor?: boolean;
}) {
  const density = useTranscriptDetail();
  switch (row.kind) {
    case "step":
      if (isContextInjectionStep(row.step) && density !== "verbose") {
        return null;
      }
      return (
        <Arrives id={row.key}>
          <StepRow
            step={row.step}
            harness={harness}
            decision={row.decision}
            live={live}
            seen={rowSources(row).at(-1)}
          />
        </Arrives>
      );
    case "progress":
      return (
        // Keyed by the item: the fold remounts the answer outside the rows, and
        // the reading position finds it again by this key.
        <div
          className="chat-turn-response"
          data-anchor={row.item.id}
          data-seen={rowSources(row).at(-1)}
        >
          <Response
            item={row.item}
            harness={harness}
            showAuthor={!hideAuthor}
          />
        </div>
      );
    case "record":
      return <RecordStep change={row.change} anchor={`record:${row.key}`} />;
    case "receipt":
      return (
        <Arrives id={row.key}>
          <Receipt item={row.item} />
        </Arrives>
      );
    case "note":
      return <Note item={row.item} />;
    case "sub_agent":
      return (
        <Arrives id={row.key}>
          <SubAgentRow item={row.item} onOpen={actions.openSubAgent} />
        </Arrives>
      );
    case "warnings":
      return <Warnings items={row.items} harness={harness} />;
    case "reasoning":
      return <ReasoningRow item={row.item} />;
    case "plan":
      return (
        <PlanCard
          item={row.item}
          readOnly={readOnly}
          onSave={actions.savePlan}
        />
      );
  }
});

/**
 * A stretch of a turn's work, between two progress notes. While it is in progress
 * its steps show as they come, and when it finishes in view they stay put until it
 * has left the view (the turn's own rule), so nothing above the newest line moves.
 * Then it folds to one muted row, which opens to its steps. A stretch that was
 * already done when it first showed starts folded; the person's own toggle wins.
 */
function FoldWords({ words }: { words: string }) {
  return words.split(" · ").map((part, index) => (
    <Fragment key={index}>
      {index > 0 && " · "}
      {part.endsWith("after a test changed") ? (
        <span data-test-changed="">{part}</span>
      ) : (
        part
      )}
    </Fragment>
  ));
}

const StretchView = memo(function StretchView({
  stretch,
  chatId,
  harness,
  readOnly,
  actions,
  live,
  open: always,
  defaultOpen = false,
  hideAuthor = false,
  revealed,
  found,
  beforeCurrent,
  pinResults,
  resultsOnly,
  onInspect,
  unreadRow,
  unreadLine,
}: {
  stretch: Stretch;
  chatId: string;
  harness: string;
  readOnly: boolean;
  actions: TranscriptActions;
  live: boolean;
  /** Its steps show with no row of their own: the turn is its one stretch, or a stop was not confirmed. */
  open: boolean;
  defaultOpen?: boolean;
  hideAuthor?: boolean;
  /** Counts the times the turn's records row asked for its changes to be shown. */
  revealed: number;
  found?: boolean | undefined;
  beforeCurrent?: ReactNode;
  pinResults: boolean;
  resultsOnly: boolean;
  onInspect: (key: string) => void;
  unreadRow?: string | undefined;
  unreadLine?: ReactNode;
}) {
  const prefix = `${chatId}:stretch:`;
  const stretchKey = prefix + stretch.key;
  const running = stretch.ongoing
    ? stretch.rows.findIndex(
        (row) => row.kind === "step" && row.step.state === "running",
      )
    : -1;
  const [inspectedCurrent, setInspectedCurrent] = useState<string>();
  const inspectedIndex = stretch.rows.findIndex(
    (row) => row.key === inspectedCurrent,
  );
  // Keep the partition that mounts an inspected Step in place through settlement.
  // The open output can keep its focus and internal scroll when later Steps arrive.
  const current =
    inspectedIndex >= 0 && (running < 0 || inspectedIndex < running)
      ? inspectedIndex
      : running;
  const currentKey = stretch.rows[current]?.key;
  const partitioned = current > 1 && (!always || inspectedIndex >= 0);
  const previous = partitioned ? stretch.rows.slice(0, current) : stretch.rows;
  const connectorNames = useContext(ConnectorNamesContext);
  const label =
    partitioned || connectorNames.size
      ? stretchWords(previous, connectorNames)
      : stretch.label;
  const [summary, failures] = label.split(/ · (?=\d+ failed$)/);
  const members = previous.flatMap((row) =>
    row.kind === "step" ? (row.step.sourceKeys ?? [row.key]) : [row.key],
  );
  const [toggled, setToggled] = useState(() =>
    unreadRow === undefined ? savedToggle(prefix, members) : undefined,
  );
  // The records row opened this stretch (it is in `toggles` already): follow it.
  const seen = useRef(revealed);
  useEffect(() => {
    if (seen.current === revealed) return;
    seen.current = revealed;
    setToggled(toggles.get(stretchKey));
  }, [revealed, stretchKey]);
  const reading = useReading();
  const [inspected, setInspected] = useState(false);
  const stretchReading = useMemo<Reading>(
    () => ({
      ...reading,
      keep(element, openedId) {
        if (openedId) {
          setInspected(true);
          if (currentKey) {
            setInspectedCurrent((key) => key ?? currentKey);
            onInspect(stretch.key);
          }
        }
        reading.keep(element, openedId);
      },
    }),
    [reading, currentKey, onInspect, stretch.key],
  );
  const currentReading = useMemo<Reading>(
    () => ({
      ...reading,
      keep(element, openedId) {
        if (openedId && currentKey) {
          setInspectedCurrent((key) => key ?? currentKey);
          onInspect(stretch.key);
        }
        reading.keep(element, openedId);
      },
    }),
    [reading, currentKey, onInspect, stretch.key],
  );
  const part = useRef<HTMLDivElement>(null);
  const rowButton = useRef<HTMLButtonElement>(null);
  const bodyId = useId();
  const rowId = useId();
  const kept = useKeptOpen(!stretch.ongoing, part, inView);
  // Shown bare (steps only) while it is the work going on, or kept after it ends in
  // view, so the row does not appear above steps someone is reading.
  const singleton = previous.length === 1 ? previous[0] : undefined;
  const bare =
    always ||
    (!partitioned && singleton?.kind === "step" && !singleton.step.explored) ||
    (!partitioned && toggled === undefined && (kept || pinResults));
  // A new running Step can add a work line above the Steps already in use.
  const open =
    bare ||
    (toggled ??
      (defaultOpen || unreadRow !== undefined || (partitioned && inspected))) ||
    found;
  const toggle = () => {
    toggles.set(stretchKey, !open);
    setToggled(!open);
    // The row stays where the reader clicked it.
    if (rowButton.current)
      reading.keep(rowButton.current, open ? undefined : bodyId);
    // Collapsing with focus inside leaves focus on the row.
    if (open) rowButton.current?.focus();
  };
  // A stretch of one merged Explored row opens to its files, not to a row that says
  // the same words again.
  const only = stretch.rows.length === 1 ? stretch.rows[0] : undefined;
  const explored =
    only?.kind === "step" && only.step.explored ? only.step : undefined;
  const renderRow = (row: TurnRow) => (
    <Fragment key={row.key}>
      {row.key === unreadRow && unreadLine}
      <Row
        row={row}
        harness={harness}
        readOnly={readOnly}
        actions={actions}
        live={live}
        hideAuthor={hideAuthor}
      />
    </Fragment>
  );
  const results = beforeCurrent && (
    <ReadingContext value={currentReading}>{beforeCurrent}</ReadingContext>
  );
  const rows = (
    <ReadingContext value={stretchReading}>
      {previous.map((row, index) => (
        <Fragment key={row.key}>
          {!partitioned && index === current && results}
          {!resultsOnly && renderRow(row)}
        </Fragment>
      ))}
    </ReadingContext>
  );
  const view = (
    <div ref={part} className="chat-stretch">
      {!open && previous.some((row) => row.key === unreadRow) && unreadLine}
      {!bare && !resultsOnly && (
        <button
          ref={rowButton}
          id={rowId}
          type="button"
          className="chat-fold chat-stretch-row"
          {...anchorGroup("stretch", members)}
          data-seen={
            open ? undefined : rowSources(previous[previous.length - 1]!).at(-1)
          }
          aria-expanded={open}
          aria-controls={open ? bodyId : undefined}
          aria-label={label}
          onClick={toggle}
        >
          <span>
            <FoldWords words={summary ?? ""} />
          </span>
          {failures && <span className="chat-turn-failed"> · {failures}</span>}
          {open ? (
            <ChevronDown size={14} aria-hidden />
          ) : (
            <ChevronRight size={14} aria-hidden />
          )}
        </button>
      )}
      {open &&
        (bare ? (
          <div
            className="chat-turn-rows"
            data-step-group={always && !stretch.ongoing ? "" : undefined}
          >
            {rows}
          </div>
        ) : (
          <div
            id={bodyId}
            className="chat-turn-rows chat-stretch-steps"
            data-step-group=""
            role={resultsOnly ? undefined : "group"}
            aria-labelledby={resultsOnly ? undefined : rowId}
          >
            {explored && !found && unreadRow === undefined ? (
              <StepDetail
                id={`${bodyId}-files`}
                step={explored}
                harness={harness}
              />
            ) : (
              rows
            )}
          </div>
        ))}
      {!open && !resultsOnly && (
        <StepPictures
          pictures={previous.flatMap((row) =>
            row.kind === "step" ? (row.step.pictures ?? []) : [],
          )}
        />
      )}
      {partitioned && !resultsOnly && (
        <div className="chat-turn-rows chat-current-steps">
          <ReadingContext value={currentReading}>
            {stretch.rows.slice(current).map(renderRow)}
          </ReadingContext>
        </div>
      )}
    </div>
  );
  // Keep the Stretch mounted when live results move ahead of it.
  return (
    <>
      {partitioned && results}
      {(!resultsOnly || !partitioned) && view}
    </>
  );
});

/**
 * What a folded turn keeps visible under its work line, in order: receipts,
 * notes and background task Steps, and its sub-agents as one group, so delegated work is never hidden
 * behind "Worked for 30s".
 */
function KeptRows({
  rows,
  chatId,
  searched,
  children,
}: {
  rows: TurnRow[];
  chatId: string;
  searched: boolean;
  children: (row: TurnRow) => ReactNode;
}) {
  /** A group, as one line and its exceptions when it is a crowd. */
  const each = (group: TurnRow[]) => {
    const kind = group[0]?.kind;
    if (group.length <= CROWD || (kind !== "sub_agent" && kind !== "step"))
      return group.map(children);
    return (
      <TranscriptCrowd
        id={`${chatId}:crowd:${group[0]!.key}`}
        kind={kind === "sub_agent" ? "sub-agents" : "background tasks"}
        rows={group}
        searched={searched}
      >
        {children}
      </TranscriptCrowd>
    );
  };
  // Sub-agents and background Steps are work, so they sit at the work's indent under
  // the line; receipts and notes stay at the column's edge.
  const indented = (row: TurnRow) =>
    row.kind === "sub_agent" || row.kind === "step";
  const groups: TurnRow[][] = [];
  for (const row of rows) {
    const last = groups.at(-1);
    if (
      last &&
      indented(last[0]!) === indented(row) &&
      (last[0]?.kind === "sub_agent") === (row.kind === "sub_agent")
    )
      last.push(row);
    else groups.push([row]);
  }
  return groups.map((group) =>
    group[0]?.kind === "sub_agent" ? (
      <div key={group[0].key} className="chat-turn-rows chat-subagent-kept">
        <SubAgentGroup rows={group}>{each(group)}</SubAgentGroup>
      </div>
    ) : (
      <div
        key={group[0]?.key}
        className={
          indented(group[0]!)
            ? "chat-turn-rows chat-subagent-kept"
            : "chat-turn-rows"
        }
      >
        {each(group)}
      </div>
    ),
  );
}

/** Fold toggles the person made, by Chat and turn; they win for the session. */
const toggles = new Map<string, boolean>();

/** The first loaded row can change when earlier history joins a folded group. */
function savedToggle(prefix: string, ids: readonly string[]) {
  for (const id of ids) {
    const value = toggles.get(prefix + id);
    if (value !== undefined) return value;
  }
}

/** The separate arrival keys become known only when the receipt can be shown. */
function connectorReceipt(turn: Turn) {
  if (turn.live) return null;
  const rows = turn.rows.flatMap((row): ConnectorReceiptEntry[] => {
    const call = row.kind === "step" ? row.step.ticketd?.[0] : undefined;
    return call?.receipt
      ? [
          {
            id: `connector-receipt-row:${row.key}`,
            call,
            receipt: call.receipt,
          },
        ]
      : [];
  });
  return rows.length ? { id: `connector-receipt:${turn.key}`, rows } : null;
}

type RecoveryAction = {
  connectorId: string;
  recovery: ConnectorRecovery;
  /** What the call was for: "Read comments on FP-214". */
  attempt: string;
};

const noRecoveryActions: readonly RecoveryAction[] = [];

/** Keep recovery at its affected turn until that connector succeeds. */
function recoveryActionsByTurn(parts: TranscriptPart[]) {
  const latest = new Map<string, RecoveryAction & { turn: string }>();
  for (const part of parts) {
    if (part.kind !== "turn") continue;
    for (const row of part.turn.rows) {
      if (row.kind !== "step" || row.step.kind !== "run") continue;
      for (const call of row.step.ticketd ?? []) {
        if (!call.connector) continue;
        if (call.recovery) {
          latest.set(call.connector, {
            connectorId: call.connector,
            recovery: call.recovery,
            attempt: connectorAction(call),
            turn: part.turn.key,
          });
        } else if (row.step.state === "done") {
          latest.delete(call.connector);
        }
      }
    }
  }
  const byTurn = new Map<string, RecoveryAction[]>();
  for (const { turn, ...action } of latest.values()) {
    const actions = byTurn.get(turn) ?? [];
    actions.push(action);
    byTurn.set(turn, actions);
  }
  return byTurn;
}

/**
 * A turn. While it runs its rows show as they come. Once it ends they fold under
 * one muted row, and the final response and end marker stay outside. A turn the
 * person is reading in, or that holds focus, folds once it is out of view; a stop
 * that was not confirmed stays open.
 */
const TurnView = memo(function TurnView({
  turn,
  chat,
  chatId,
  harness,
  readOnly,
  actions,
  live,
  searched,
  alwaysOpen = false,
  isLatestAnswer = true,
  recoveryActions,
  arrival,
}: {
  turn: Turn;
  chat: Pick<ChatState, "id" | "folder" | "activity">;
  chatId: string;
  harness: string;
  readOnly: boolean;
  actions: TranscriptActions;
  live: boolean;
  searched?: ChatSearchMatch | undefined;
  alwaysOpen?: boolean;
  isLatestAnswer?: boolean;
  recoveryActions: readonly RecoveryAction[];
  arrival?: { ids: ReadonlySet<string>; line: ReactNode } | undefined;
}) {
  const outsideChanges = connectorReceipt(turn);
  const connectorNames = useContext(ConnectorNamesContext);
  const density = useTranscriptDetail();
  const inSubAgent = useContext(InSubAgent);
  const subAgentBranch = useContext(SubAgentsContext);
  const answering = useAskedAgent(...turn.ids);
  const ran = useContext(HandoverTranscriptContext)?.ranOn;
  const ranOn: RanOn | undefined = ran?.get(turn.saves?.turnId ?? "");
  const {
    adviceByAnswer,
    onAdviceChange = noop,
    discussion,
    paused,
  } = useAgentChat();
  // An answer cut off before a word has no author to name: the card speaks.
  const cut = discussion && paused === "Interrupted" && !turn.final;
  const asked = turn.ids
    .map((id) => adviceByAnswer?.get(id))
    .find((found) => found !== undefined);
  const key = `${chatId}:${turn.key}`;
  const generatedPictures = useMemo(() => {
    const pictures = new Map<string, StepPicture>();
    for (const row of turn.rows) {
      if (row.kind !== "step") continue;
      for (const picture of row.step.pictures ?? []) {
        if (picture.kind === "generated_image")
          pictures.set(picture.id, picture);
      }
    }
    return [...pictures.values()];
  }, [turn.rows]);
  const [toggled, setToggled] = useState(() =>
    arrival === undefined ? savedToggle(`${chatId}:`, turn.ids) : undefined,
  );
  const [commitInspection, setCommitInspection] = useState<{
    stretch: string;
    openCards: readonly string[];
  }>();
  const reading = useReading();
  const part = useRef<HTMLDivElement>(null);
  const rowButton = useRef<HTMLButtonElement>(null);
  const bodyId = useId();
  const rowId = useId();
  const stepCountId = useId();
  // A turn that ends in view of someone reading, or with focus inside, stays open
  // until it leaves the view.
  const kept = useKeptOpen(
    !turn.live,
    part,
    (element, scroller) => !reading.follows() && inView(element, scroller),
  );
  // A turn seen running here fades its fold row in when it ends; history doesn't.
  const [endsHere] = useState(turn.live);
  // Answered questions, ticketd notes, and still-running sub-agents or background
  // tasks stay visible outside the fold; finished work folds inside the turn line.
  const { tasks: backgroundTasks } = useContext(BackgroundTasksContext);
  const keeps = (each: TurnRow) => {
    if (each.kind === "receipt" || each.kind === "note") return true;
    if (each.kind === "sub_agent") {
      if (each.item.status === "running") return true;
      const branch = subAgentBranch(each.item.sub_agent);
      return Boolean(
        branch?.live || branch?.needsApproval || branch?.needsReply,
      );
    }
    return (
      each.kind === "step" &&
      Boolean(each.step.sourceKeys?.[0]?.endsWith(":0")) &&
      backgroundTasks.some(
        (task) => task.tool_id === each.step.toolId && task.state === "running",
      )
    );
  };
  const summaryOnly =
    !alwaysOpen &&
    density === "summary" &&
    !turn.live &&
    !turn.unconfirmed &&
    !arrival &&
    !searched;
  const rowVisible = (each: TurnRow) =>
    density === "verbose" ||
    each.kind !== "step" ||
    !isContextInjectionStep(each.step);
  const visibleRows = turn.rows.filter(rowVisible);
  // Still-running rows remain counted in the summary line while staying visible beneath it.
  const onlyRow = visibleRows.length === 1 ? visibleRows[0] : undefined;
  const oneStep =
    onlyRow?.kind === "step" &&
    !inSubAgent &&
    !turn.marker &&
    !onlyRow.step.explored &&
    !backgroundTasks.some((task) => task.tool_id === onlyRow.step.toolId);
  const folds = !oneStep && visibleRows.some((row) => !keeps(row));
  const showFoldButton = !alwaysOpen && !summaryOnly && !turn.live && folds;
  const useMainSummary = !inSubAgent && !turn.live;
  const showSummaryStatic =
    !showFoldButton &&
    useMainSummary &&
    (summaryOnly || turn.unconfirmed || Boolean(turn.marker));
  const summaryLineShowsAuthor = !inSubAgent;
  const replyTime =
    useMainSummary &&
    !showFoldButton &&
    !showSummaryStatic &&
    Boolean(turn.started);
  const open =
    !showFoldButton ||
    Boolean(searched) ||
    (toggled ??
      (density === "verbose" ||
        turn.unconfirmed ||
        kept ||
        arrival !== undefined ||
        commitInspection !== undefined));
  const toggle = () => {
    const next = !open;
    if (!next) setCommitInspection(undefined);
    toggles.set(key, next);
    setToggled(next);
    // The row stays where the reader clicked it.
    if (rowButton.current)
      reading.keep(rowButton.current, next ? bodyId : undefined);
    // Collapsing with focus inside leaves focus on the row.
    if (!next) rowButton.current?.focus();
  };
  const rowLive = live && turn.live;
  const [revealed, setRevealed] = useState(0);
  const row = (each: TurnRow) => (
    <Fragment key={each.key}>
      {each.key === unreadRow && arrival?.line}
      <Row
        row={each}
        harness={harness}
        readOnly={readOnly}
        actions={actions}
        live={rowLive}
        hideAuthor={summaryLineShowsAuthor}
      />
    </Fragment>
  );
  const artifactCards = (
    <TurnArtifactCards
      chatId={chatId}
      saves={turn.saves}
      response={turn.final?.text}
    />
  );
  const [inspectedStretch, setInspectedStretch] = useState<string>();
  const inspectedResultsStretch =
    open && commitInspection
      ? turn.blocks.find(
          (block) =>
            block.kind === "stretch" && block.key === commitInspection.stretch,
        )
      : undefined;
  const resultsStretch =
    inspectedResultsStretch ??
    (turn.live
      ? (turn.blocks.find(
          (block) =>
            block.kind === "stretch" &&
            block.ongoing &&
            block.rows.some(
              (row) =>
                row.kind === "step" &&
                row.step.state === "running" &&
                rowVisible(row),
            ),
        ) ??
        turn.blocks.find(
          (block) => block.kind === "stretch" && block.key === inspectedStretch,
        ))
      : undefined);
  const resultsBeforeWork = resultsStretch !== undefined;
  // Results can render after a reply even when the report was recorded first.
  const laterSeen = (first: string | undefined, second: string | undefined) =>
    first && second
      ? lastOf(turn.ids, (id) => id === first || id === second)
      : (first ?? second);
  const filesId =
    !turn.live && turn.files?.files.length ? turn.files.id : undefined;
  const finalId = turn.final?.sourceIds?.at(-1) ?? turn.final?.id;
  const seenByReply = resultsBeforeWork ? laterSeen(filesId, finalId) : finalId;
  const seenByEnd = laterSeen(seenByReply, turn.marker?.id);
  const seenByFiles = resultsBeforeWork
    ? filesId
    : laterSeen(seenByEnd, filesId);
  const showWorkRows = !summaryOnly && open;
  const showSubAgentResults =
    Boolean(turn.ended && turn.final) &&
    turn.rows.some((row) => row.kind === "sub_agent") &&
    !turn.rows.some(
      (row) => row.kind === "sub_agent" && row.item.status === "running",
    );
  const unreadRow =
    arrival && showWorkRows
      ? visibleRows.find((row) =>
          rowSources(row).some((id) => arrival.ids.has(id)),
        )?.key
      : undefined;
  const beforeReply =
    arrival &&
    unreadRow === undefined &&
    turn.final &&
    (turn.final.sourceIds ?? [turn.final.id]).some((id) => arrival.ids.has(id));
  const beforeFiles =
    arrival &&
    unreadRow === undefined &&
    !beforeReply &&
    !turn.live &&
    turn.files &&
    turn.files.files.length > 0 &&
    arrival.ids.has(turn.files.id);
  const commitCards = (
    <ChatGitCommitCards
      chat={chat}
      turn={turn}
      {...(actions.openPreview !== undefined && {
        onOpenCommit: (commit, opener) =>
          actions.openPreview?.(
            {
              kind: "turn-changes",
              title: `Commit ${commit.shortSha}`,
              scope: `commit:${commit.sha}`,
              comparison: `commit:${commit.sha}`,
            },
            opener,
          ),
      })}
      {...(resultsStretch !== undefined && {
        onDisclosureChange: (key, expanded) => {
          setCommitInspection((inspection) => {
            if (!expanded && !inspection) return undefined;
            const openCards = inspection?.openCards ?? [];
            return {
              stretch: inspection?.stretch ?? resultsStretch.key,
              openCards: expanded
                ? [...openCards, key]
                : openCards.filter((card) => card !== key),
            };
          });
        },
      })}
    />
  );
  const settledChanges = (
    <>
      {!turn.live &&
        turn.files &&
        turn.files.state !== "running" &&
        turn.files.files.length > 0 && (
          <>
            {beforeFiles && arrival?.line}
            <div
              className="chat-changed"
              data-anchor={turn.files.id}
              data-seen={seenByFiles}
            >
              <FilesSummary
                item={turn.files}
                commandEdits={turn.commandEdits ?? false}
                onOpen={actions.openFile}
                onPreview={actions.openPreview}
              />
            </div>
          </>
        )}
      <TurnChecks
        turn={turn}
        renderCheck={(step, result, failed) => (
          <StepRow
            key={step.sourceKeys?.[0]}
            step={step}
            harness={harness}
            live={false}
            check={{ result, failed }}
          />
        )}
      />
      {!turn.live && turn.changes.length > 0 && (
        <div className="chat-changed" {...anchorGroup("changes", turn.ids)}>
          {/* Never folded; "N more" opens the fold, where each is a step row. */}
          <ReceiptRow
            changes={turn.changes}
            turnKey={turn.key}
            onMore={() => {
              // Each change is a step row, inside the stretch that holds it: open those too.
              for (const block of turn.blocks)
                if (
                  block.kind === "stretch" &&
                  block.rows.some((each) => each.kind === "record")
                )
                  toggles.set(`${chatId}:stretch:${block.key}`, true);
              setRevealed((count) => count + 1);
              if (!open) toggle();
            }}
          />
        </div>
      )}
    </>
  );
  // While a commit is inspected, append the rest of the settled results to the
  // same card. After the commit closes and focus leaves, it moves below the reply.
  const resultCard = (
    <Card
      data-chat-results=""
      role="group"
      aria-label="Turn results"
      onBlur={(event) => {
        if (
          commitInspection?.openCards.length === 0 &&
          !event.currentTarget.contains(event.relatedTarget)
        ) {
          setCommitInspection(undefined);
        }
      }}
    >
      {turn.screenshots && (
        <TurnScreenshots
          key={chatId}
          chatId={chatId}
          source={turn.screenshots}
        />
      )}
      {artifactCards}
      {resultsBeforeWork && commitCards}
      {settledChanges}
      {!resultsBeforeWork && commitCards}
    </Card>
  );
  const blockView = (block: (typeof turn.blocks)[number]) =>
    block.kind === "stretch" ? (
      block.rows.some(rowVisible) ? (
        <StretchView
          key={block.key}
          stretch={block}
          chatId={chatId}
          harness={harness}
          readOnly={readOnly}
          actions={actions}
          live={rowLive}
          // A stretch of only still-running background task Steps has nothing to summarise;
          // finished turns fold at one level behind the turn's summary line.
          open={showFoldButton || turn.unconfirmed || block.rows.every(keeps)}
          defaultOpen={density === "verbose"}
          hideAuthor={summaryLineShowsAuthor}
          revealed={revealed}
          found={searched?.stretch === block.key}
          beforeCurrent={block === resultsStretch ? resultCard : undefined}
          pinResults={block === inspectedResultsStretch}
          resultsOnly={!showWorkRows}
          onInspect={setInspectedStretch}
          unreadRow={
            block.rows.some((row) => row.key === unreadRow)
              ? unreadRow
              : undefined
          }
          unreadLine={arrival?.line}
        />
      ) : null
    ) : rowVisible(block) ? (
      row(block)
    ) : null;
  // Sub-agents, or background tasks, started together are one crowd.
  const crowdKind = (block: (typeof turn.blocks)[number]) => {
    if (block.kind === "sub_agent") return "sub-agents";
    return block.kind === "stretch" && block.rows.every(keeps)
      ? "background tasks"
      : null;
  };
  const runs: {
    kind: ReturnType<typeof crowdKind>;
    blocks: typeof turn.blocks;
  }[] = [];
  for (const block of turn.blocks) {
    const kind = crowdKind(block);
    const last = runs.at(-1);
    if (kind && last?.kind === kind) last.blocks.push(block);
    else runs.push({ kind, blocks: [block] });
  }
  const blocks = runs.map((run) => {
    if (!showWorkRows) {
      return run.blocks.map((block) =>
        block === inspectedResultsStretch ? blockView(block) : null,
      );
    }
    const rows = run.blocks.flatMap((block) =>
      block.kind === "stretch" ? block.rows : [block],
    );
    const inner =
      !run.kind ||
      rows.length <= CROWD ||
      rows.some((row) => row.key === unreadRow) ? (
        run.blocks.map(blockView)
      ) : (
        <TranscriptCrowd
          key={rows[0]!.key}
          id={`${chatId}:crowd:${rows[0]!.key}`}
          kind={run.kind}
          rows={rows}
          searched={Boolean(searched)}
        >
          {row}
        </TranscriptCrowd>
      );
    if (run.kind !== "sub-agents") return inner;
    return (
      <SubAgentGroup
        key={rows[0]!.key}
        rows={rows}
        screenshots={showSubAgentResults ? "hidden" : "inline"}
      >
        {inner}
      </SubAgentGroup>
    );
  });
  const stepCount = useMemo(() => visibleStepCount(turn.rows), [turn.rows]);
  // Deduplicate resumed sub-agents by id, using the last run's state in this turn.
  const { subAgentCount, failedSubAgentCount } = useMemo(() => {
    const states = new Map<string, ItemOf<"sub_agent">["status"]>();
    for (const each of turn.rows) {
      if (each.kind === "sub_agent") {
        states.set(each.item.sub_agent, each.item.status);
      }
    }
    let failed = 0;
    for (const status of states.values()) {
      if (status === "failed") failed += 1;
    }
    return { subAgentCount: states.size, failedSubAgentCount: failed };
  }, [turn.rows]);
  const keptRows = visibleRows.filter(keeps);
  const hasKeptWork = keptRows.length > 0;
  const work =
    showFoldButton ||
    showSummaryStatic ||
    (!summaryOnly && visibleRows.length > 0) ||
    hasKeptWork;
  const mainSummaryBase = summaryOnly
    ? (turn.summarySpan ?? turn.summaryLabel ?? turn.label)
    : (turn.summaryLabel ?? turn.label);
  const showMainBase =
    !showSummaryStatic ||
    summaryOnly ||
    Boolean(turn.ended) ||
    mainSummaryBase !== "Worked";
  const summaryWords = useMainSummary ? (
    <span>
      <span className="chat-turn-author">{harness}</span>
      {showMainBase && (
        <>
          {" · "}
          <FoldWords words={mainSummaryBase} />
        </>
      )}
      {!summaryOnly && stepCount > 0 && (
        <>
          {" · "}
          <span className="chat-turn-steps" id={stepCountId}>
            {stepCount} {stepCount === 1 ? "step" : "steps"}
          </span>
        </>
      )}
      {!summaryOnly && subAgentCount > 0 && (
        <>
          {" · "}
          <span className="chat-turn-subagents">
            {subAgentCount} {subAgentCount === 1 ? "sub-agent" : "sub-agents"}
          </span>
        </>
      )}
      {failedSubAgentCount > 0 && (
        <>
          {" · "}
          <span className="chat-turn-failed">{failedSubAgentCount} failed</span>
        </>
      )}
    </span>
  ) : (
    <span>
      <FoldWords words={turn.label} />
      {stepCount > 0 && (
        <span aria-hidden>
          {" · "}
          <span className="chat-turn-steps" id={stepCountId}>
            {stepCount} {stepCount === 1 ? "step" : "steps"}
          </span>
        </span>
      )}
    </span>
  );
  const workLabel =
    showFoldButton && useMainSummary && !turn.marker
      ? stretchWords(
          visibleRows.filter((row) => !keeps(row)),
          connectorNames,
        )
      : "";
  const [summaryDescription, failedSteps] =
    workLabel.split(/ · (?=\d+ failed$)/);
  const failedCount =
    (failedSteps ? Number.parseInt(failedSteps, 10) : 0) + failedSubAgentCount;
  const showsDescription = Boolean(
    summaryDescription && summaryDescription !== "Worked",
  );
  const failedLabel = failedCount > 0 ? ` · ${failedCount} failed` : "";
  const workDetails = [
    harness,
    mainSummaryBase,
    stepCount > 0 && `${stepCount} ${stepCount === 1 ? "step" : "steps"}`,
    subAgentCount > 0 &&
      `${subAgentCount} ${subAgentCount === 1 ? "sub-agent" : "sub-agents"}`,
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    // One unit includes work, the response, changes, and its action row.
    <div
      className="chat-turn-unit"
      data-agent={(answering || ranOn) && !cut ? "" : undefined}
      data-cut={cut ? "" : undefined}
      data-chat-jump={turn.key}
      data-seen={
        !work && !turn.final && !turn.marker ? turn.ids.at(-1) : undefined
      }
    >
      {unreadRow === undefined && !beforeReply && !beforeFiles && arrival?.line}
      {answering && !cut && (
        <AgentAuthor
          agent={answering}
          time={<TurnTime turn={turn} />}
          ranOn={
            ranOn &&
            [ranOn.harness.name, ranOn.model].filter(Boolean).join(" · ")
          }
        />
      )}
      {!answering && ranOn && !cut && (
        <HarnessAuthor ranOn={ranOn} time={<TurnTime turn={turn} />} />
      )}
      {answering && asked && (
        <AdviceFold advice={asked} lead={answering} onChange={onAdviceChange} />
      )}
      {work && (
        <div
          ref={part}
          className="chat-turnpart"
          data-fold={showFoldButton || showSummaryStatic ? "" : undefined}
          data-subagents={
            turn.rows.some((each) => each.kind === "sub_agent") ? "" : undefined
          }
          {...anchorGroup("turn", turn.ids)}
          data-seen={
            !showWorkRows && !turn.final && !turn.marker
              ? turn.ids.at(-1)
              : undefined
          }
        >
          {(showFoldButton || showSummaryStatic) && (
            <div className="chat-foldline">
              {showFoldButton ? (
                // A plain row, not a Button: the turn's whole fold line is the target.
                <button
                  ref={rowButton}
                  id={rowId}
                  type="button"
                  className="chat-fold"
                  data-fresh={endsHere ? "" : undefined}
                  aria-expanded={open}
                  aria-controls={open ? bodyId : undefined}
                  aria-describedby={
                    !useMainSummary && stepCount > 0 ? stepCountId : undefined
                  }
                  aria-label={
                    showsDescription
                      ? `${summaryDescription}${failedLabel}`
                      : undefined
                  }
                  aria-description={
                    showsDescription && !open ? workDetails : undefined
                  }
                  onClick={toggle}
                >
                  {showsDescription && !open ? (
                    <>
                      <span>
                        <FoldWords words={summaryDescription ?? ""} />
                      </span>
                      {failedLabel && (
                        <span className="chat-turn-failed">{failedLabel}</span>
                      )}
                    </>
                  ) : (
                    summaryWords
                  )}
                  {open ? (
                    <ChevronDown size={13} aria-hidden />
                  ) : (
                    <ChevronRight size={13} aria-hidden />
                  )}
                </button>
              ) : (
                <div
                  className="chat-fold chat-fold-summary"
                  data-fresh={endsHere ? "" : undefined}
                >
                  {summaryWords}
                </div>
              )}
              <TurnTime turn={turn} />
            </div>
          )}
          {(showWorkRows || inspectedResultsStretch) && (
            <div
              id={showFoldButton ? bodyId : undefined}
              className="chat-turn-rows"
              data-folded={showFoldButton ? "" : undefined}
              role={showFoldButton ? "group" : undefined}
              aria-labelledby={showFoldButton ? rowId : undefined}
            >
              {blocks}
            </div>
          )}
          {!showWorkRows && hasKeptWork && (
            <KeptRows
              rows={keptRows}
              chatId={chatId}
              searched={Boolean(searched)}
            >
              {row}
            </KeptRows>
          )}
        </div>
      )}
      {/* A sub-agent turn with no work shows its time on a quiet line, where its
          work line would be. An Agent's answer has it beside the name. */}
      {!useMainSummary &&
        !answering &&
        (!work || summaryOnly) &&
        !turn.live &&
        turn.started &&
        turnClock(turn.started) && (
          <div className="chat-turnpart" data-fold="" data-quiet="">
            <div className="chat-foldline">
              <TurnTime turn={turn} />
            </div>
          </div>
        )}
      {recoveryActions.map((action) => (
        <ChatConnectorRecovery
          key={`${action.connectorId}:${action.recovery}`}
          {...action}
          agent={harness}
        />
      ))}
      {outsideChanges && <UnconfirmedChanges rows={outsideChanges.rows} />}
      {turn.plan && (
        <div data-anchor={turn.plan.id} data-seen={turn.plan.id}>
          <PlanCard
            item={turn.plan}
            readOnly={readOnly}
            onSave={actions.savePlan}
          />
        </div>
      )}
      {beforeReply && arrival?.line}
      {turn.final && (
        <div data-anchor={turn.final.id} data-seen={seenByReply}>
          <Response
            item={turn.final}
            artifactCards
            harness={harness}
            showAuthor={!summaryLineShowsAuthor}
            onSave={readOnly ? undefined : actions.saveAsDocument}
          />
        </div>
      )}
      {/* An answer that broke partway says so where its words end. */}
      {discussion && turn.final && turn.marker?.reason === "failed" && (
        <p className="agent-cut-line">The answer stops here.</p>
      )}
      {turn.marker && (
        <div data-anchor={turn.marker.id} data-seen={seenByEnd}>
          <StopMarker
            item={turn.marker}
            harness={harness}
            detailShown={failureMarkerMatches(turn.marker, turn.final?.text)}
          />
        </div>
      )}
      {!turn.live && generatedPictures.length > 0 && (
        <StepPictures key={chatId} pictures={generatedPictures} turnResult />
      )}
      {showSubAgentResults && (
        <SubAgentGroup key={chatId} rows={turn.rows} screenshots="result" />
      )}
      {!resultsBeforeWork && resultCard}
      {outsideChanges && <ConnectorReceipt {...outsideChanges} />}
      {replyTime && !answering ? (
        <div className="chat-turn-end">
          {turn.final && (
            <ReplyActions
              item={turn.final}
              readOnly={readOnly}
              actions={actions}
              latest={isLatestAnswer}
            />
          )}
          <TurnTime turn={turn} />
        </div>
      ) : (
        turn.final && (
          <ReplyActions
            item={turn.final}
            readOnly={readOnly}
            actions={actions}
            latest={isLatestAnswer}
          />
        )
      )}
    </div>
  );
});

/**
 * The turn's one time, on the right of its work line: its start ("14:03",
 * "Yesterday 18:40", "Nov 24"), with the exact start and end in its tooltip.
 */
function TurnTime({ turn }: { turn: Turn }) {
  if (!turn.started) return null;
  const clock = turnClock(turn.started);
  if (!clock) return null;
  return (
    <Tooltip content={turnSpanText(turn.started, turn.ended)}>
      <time className="chat-turn-time" dateTime={turn.started}>
        {clock}
      </time>
    </Tooltip>
  );
}

function StopMarker({
  item,
  harness,
  detailShown = false,
}: {
  item: ItemOf<"marker">;
  harness: string;
  detailShown?: boolean;
}) {
  const subAgent = useContext(InSubAgent);
  const text = stopMarkerText(item, harness, detailShown, subAgent);
  // Stop all with no turn: the same quiet row a sub-agent's ending has.
  if (item.reason === "sub_agents_stopped")
    return (
      <p className="chat-line chat-end-marker" data-chat-search={item.id}>
        <span className="chat-row-icon" aria-hidden="true">
          <Square size={12} fill="currentColor" className="chat-stop-mark" />
        </span>
        <span>{text}</span>
      </p>
    );
  if (item.reason === "failed") {
    return (
      <div className="step-error-box" role="status" data-chat-search={item.id}>
        <AlertCircle size={15} aria-hidden />
        <span>{text}</span>
      </div>
    );
  }
  return (
    <p className="chat-line" data-chat-search={item.id}>
      {/* Filled, the stop sign does not read as an empty checkbox. */}
      <Square
        size={12}
        fill="currentColor"
        className="chat-stop-mark"
        aria-hidden
      />
      <span>{text}</span>
    </p>
  );
}

const SESSION_HISTORY = {
  last_response: () => "the last response",
  last_messages: (count: number) => `the last ${count} messages`,
  all: () => "the whole conversation",
  picked: (count: number) =>
    `${count} picked ${count === 1 ? "message" : "messages"}`,
} as const;

/** An item outside any turn: your message, a session divider, a lone marker. */
const Item = memo(function Item({
  item,
  harness,
  readOnly,
  actions,
  isLatestAnswer = true,
}: {
  item: TranscriptItem;
  harness: string;
  readOnly: boolean;
  actions: TranscriptActions;
  isLatestAnswer?: boolean;
}) {
  const coveredSession = useContext(HandoverTranscriptContext)?.covered.has(
    item.id,
  );
  switch (item.kind) {
    case "reasoning":
      return <ReasoningRow item={item} />;
    case "plan":
      // While its turn runs, the plan lives in the activity dock.
      return (
        <PlanCard item={item} readOnly={readOnly} onSave={actions.savePlan} />
      );
    case "files":
      return (
        <FilesSummary
          item={item}
          commandEdits={false}
          onOpen={actions.openFile}
          onPreview={actions.openPreview}
        />
      );
    case "user":
      return <UserMessage item={item} actions={actions} />;
    case "response":
      // Outside any turn the response is its own final one.
      return (
        <div className="chat-turn-unit">
          <Response
            item={item}
            harness={harness}
            onSave={readOnly ? undefined : actions.saveAsDocument}
          />
          <ReplyActions
            item={item}
            readOnly={readOnly}
            actions={actions}
            latest={isLatestAnswer}
          />
        </div>
      );
    case "handover":
      return <HandoverDivider item={item} />;
    case "session": {
      if (coveredSession) return null;
      const label =
        item.history === "none"
          ? "Fresh session · no earlier messages imported"
          : `Fresh session · started with ${SESSION_HISTORY[item.history](item.count)}`;
      return (
        <div className="chat-divider" role="separator" aria-label={label}>
          {label}
        </div>
      );
    }
    case "marker":
      return item.reason === "warning" ? (
        <Warnings items={[item]} harness={harness} />
      ) : item.reason === "note" ? (
        <Note item={item} />
      ) : (
        <StopMarker item={item} harness={harness} />
      );
    default:
      return null;
  }
});

/**
 * Where a message would be, when the person did not start the turn: "Started by
 * Claude Code: sub-agent finished · Title". The title opens that sub-agent. A turn the
 * harness started with no sub-agent finished (it resumed after a background command) only
 * says who started it; ticketd's wake always follows a sub-agent that finished.
 */
function StartedLine({
  by,
  finished,
  continued,
  afterLimit,
  agent,
  opener,
  onOpen,
}: {
  by: string;
  finished: boolean;
  continued: boolean;
  afterLimit: boolean;
  agent: SubAgent | undefined;
  opener: string;
  onOpen: ShowSubAgent | undefined;
}) {
  return (
    <div
      className="chat-part"
      data-kind="started"
      data-anchor=""
      data-chat-jump={opener}
    >
      <p className="chat-started">
        <span className="chat-row-icon" aria-hidden="true">
          <CornerDownRight size={16} />
        </span>
        <span>
          {continued
            ? `Continued by ticketd${afterLimit ? " after your usage limit reset" : ""}`
            : finished
              ? `Started by ${by}: sub-agent finished`
              : `Started by ${by}`}
        </span>
        {agent && (
          <>
            <span aria-hidden="true">·</span>
            <button
              type="button"
              className="chat-started-link"
              data-sub-agent={opener}
              onClick={() => onOpen?.(agent.id, opener)}
            >
              {agent.title}
            </button>
          </>
        )}
      </p>
    </div>
  );
}

/**
 * The live line: the spinner and what the turn is doing, shown only while no step
 * or reasoning row runs, so a turn has one spinner. `since` counts "Working for 1m 32s" from the turn's start, less the time it waited on the person; `fromShown`
 * counts from when the line appeared, for a phase the host gives no start time for.
 * The clock is not read out: one polite status says when a turn starts, waits and
 * ends.
 */
function WorkingLine({
  label,
  since,
  items = [],
  fromShown = false,
  spinner = true,
}: {
  label: string;
  since?: string;
  /** The transcript, whose requests' waits on the person are not working time. */
  items?: TranscriptItem[];
  fromShown?: boolean;
  spinner?: boolean;
}) {
  const [shown] = useState(() => Date.now());
  const now = useNow(Boolean(since) || fromShown);
  const worked = since ? workedFor(items, since, now) : NaN;
  return (
    <div className="chat-working">
      {spinner && (
        // In the step rows' 16px icon box, so the words start where theirs do.
        <span className="chat-row-icon" aria-hidden="true">
          <Spinner size={12} />
        </span>
      )}
      <Words shimmer={spinner}>
        {since ? (
          Number.isNaN(worked) || worked < 1000 ? (
            `${label}…`
          ) : (
            <>
              {label} for <span aria-hidden="true">{duration(worked)}</span>
            </>
          )
        ) : (
          label
        )}
        {/* Like the working line, no clock before a second has passed: never "0s". */}
        {fromShown && now - shown >= 1000 && (
          <span aria-hidden="true"> · {duration(now - shown)}</span>
        )}
      </Words>
    </div>
  );
}

/** The working line's words; they shimmer while the line has its spinner. */
function Words({
  shimmer,
  children,
}: {
  shimmer: boolean;
  children: ReactNode;
}) {
  return shimmer ? <Shimmer>{children}</Shimmer> : <span>{children}</span>;
}

/** How long no step must run before the working line takes the slot. */
const BETWEEN_STEPS_MS = 600;

/**
 * The working line, kept back while a step or reasoning row holds the spinner
 * and for a moment after: steps that follow each other closely keep the slot,
 * so the line does not flash between rows (MOTION-9). A turn whose first step
 * has not started shows the line at once.
 */
function BetweenSteps({
  running,
  children,
}: {
  running: boolean;
  children: ReactNode;
}) {
  const [shown, setShown] = useState(!running);
  // A step starting hides the line at once, in the same render.
  const [wasRunning, setWasRunning] = useState(running);
  if (running !== wasRunning) {
    setWasRunning(running);
    if (running) setShown(false);
  }
  useEffect(() => {
    if (running) return;
    const timer = setTimeout(() => setShown(true), BETWEEN_STEPS_MS);
    return () => clearTimeout(timer);
  }, [running]);
  return shown && !running ? children : <WorkingSlot />;
}

/** The working line's place while a turn runs and the line is not shown. */
function WorkingSlot() {
  return <div className="chat-working-slot" aria-hidden="true" />;
}

/** Above the first item that arrived while the reader was away. */
function NewMarker({
  markerRef,
  arrival,
  finished = false,
}: {
  markerRef: Ref<HTMLDivElement>;
  arrival: NonNullable<ReturnType<typeof transcriptArrival>>;
  finished?: boolean;
}) {
  const title = finished
    ? "Finished while you were away"
    : arrival.since
      ? `New since ${formatTime(new Date(arrival.since))}`
      : "New";
  return (
    <div
      ref={markerRef}
      className="chat-divider"
      role="separator"
      aria-label={[
        title === "New" ? "New since you left" : title,
        arrival.counts,
      ]
        .filter(Boolean)
        .join(" · ")}
    >
      <span className="chat-new-marker">
        <StatusDot tone="unread" />
        <span>
          {title}
          {arrival.counts && <> · {arrival.counts}</>}
        </span>
      </span>
    </div>
  );
}

/** Load the next page as the beginning of the transcript comes into view. */
export function EarlierMessages({
  history,
  loadEarlier,
}: {
  history: ChatHistoryRead;
  loadEarlier: () => void;
}) {
  const edge = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const target = edge.current;
    const root = target?.closest(".chat-scroll");
    if (!target || !root || history.loading || history.error) return;
    if (typeof IntersectionObserver === "undefined") return;

    // A completed read observes the new beginning again, including when a
    // page leaves a short transcript (such as a sub-agent's) in view.
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry?.isIntersecting) loadEarlier();
      },
      { root, rootMargin: "240px 0px 0px" },
    );
    observer.observe(target);
    return () => observer.disconnect();
  }, [history, loadEarlier]);

  return (
    <>
      <div
        ref={edge}
        data-chat-history-edge=""
        className="pointer-events-none absolute top-0 size-px"
        aria-hidden
      />
      <div role="status" className="sr-only">
        {history.loading ? "Loading earlier messages…" : ""}
      </div>
      {history.loading && (
        <div
          className="chat-history-loading text-muted-foreground"
          aria-hidden="true"
        >
          <Spinner size={20} />
        </div>
      )}
      {history.error && (
        <FailureAlert
          size="compact"
          failure={history.error}
          onRetry={() => {
            edge.current?.closest<HTMLElement>(".chat-scroll")?.focus({
              preventScroll: true,
            });
            loadEarlier();
          }}
        />
      )}
    </>
  );
}

/**
 * "Jump to latest", centred above the dock whenever the reader is not following.
 * It counts the replies that arrived since then. From the keyboard it also moves
 * focus to the message box.
 */
export const JumpToLatest = memo(function JumpToLatest({
  shown,
  items,
  onJump,
}: {
  shown: boolean;
  items: TranscriptItem[];
  onJump: (fromKeyboard: boolean) => void;
}) {
  // The last reply read is the one that was last while the reader followed.
  // Earlier history loads above it, so it does not count.
  const itemsRoot = textDeltaRoot(items);
  const last = useMemo(
    () => lastOf(itemsRoot, (item) => item.kind === "response")?.id,
    [itemsRoot],
  );
  const [read, setRead] = useState(last);
  if (!shown && read !== last) setRead(last);
  const unread = useMemo(() => {
    if (!shown) return 0;
    const replies = itemsRoot.filter((item) => item.kind === "response");
    const index = replies.findIndex((item) => item.id === read);
    return index < 0 && read !== undefined ? 0 : replies.length - 1 - index;
  }, [shown, itemsRoot, read]);
  return (
    <div
      className="chat-jump"
      data-shown={shown ? "" : undefined}
      inert={!shown}
    >
      <Presence initial={false}>
        {shown && (
          <Appear key="jump">
            <Button
              type="button"
              variant="outline"
              size="compact"
              // A click from the keyboard has no pointer position.
              onClick={(event) => onJump(event.detail === 0)}
            >
              <ArrowDown aria-hidden data-icon="inline-start" />
              Jump to latest
              {unread > 0 && (
                <span className="chat-jump-count">
                  {unread} new {unread === 1 ? "reply" : "replies"}
                </span>
              )}
            </Button>
          </Appear>
        )}
      </Presence>
    </div>
  );
});

const excerpt = (text: string) =>
  text.length > 60 ? `${text.slice(0, 60)}…` : text;

/**
 * The conversation, in the order things happened, read result-first: each turn's
 * work folds under one row once it ends. In pick mode it becomes the history
 * picker of "Resume in a fresh session": attachments stay visible and only
 * messages that can be included have a checkbox.
 * `arrival` describes what was unread when the Chat opened.
 */
export const Transcript = memo(function Transcript({
  chat,
  items,
  parts,
  requests,
  actions,
  picked,
  pickDisabled = false,
  onPick,
  arrival,
  markerRef,
  contentRef,
  lead,
  trail,
  workingName,
  requestVisible = false,
  readOnly: readOnlyView = false,
  alwaysOpenTurns = false,
  partsId,
  onEditMessage,
  revealStep,
}: {
  /** A view that only reads (a sub-agent's): nothing in it saves or sends. */
  readOnly?: boolean;
  /** Unfold turn rows directly (used when an outer sub-agent disclosure already owns folding). */
  alwaysOpenTurns?: boolean;
  /** Optional id for the wrapper around `parts`, used by an outer disclosure's `aria-controls`. */
  partsId?: string | undefined;
  /** Opens a new branched Chat draft from an eligible turn-starting user message. */
  onEditMessage?: (item: ItemOf<"user">) => void;
  revealStep?: { step: string } | undefined;
  chat: ChatState;
  items: TranscriptItem[];
  parts: TranscriptPart[];
  /** Sub-agents' pending requests, which `items` leaves out. */
  requests?: TranscriptItem[] | undefined;
  actions: TranscriptActions;
  /** Before the first part: the history control or a sub-agent view's brief. */
  lead?: ReactNode;
  /** After the last part: how a sub-agent ended. */
  trail?: ReactNode;
  /** The saved Agent the running turn answers, named on its working line. */
  workingName?: string | undefined;
  /** The surrounding Chat already shows the active request. */
  requestVisible?: boolean;
  /** Set while picking history; holds the chosen message ids. */
  picked?: ReadonlySet<string> | undefined;
  pickDisabled?: boolean;
  onPick?: (id: string, include: boolean) => void;
  arrival?: ReturnType<typeof transcriptArrival>;
  markerRef?: Ref<HTMLDivElement>;
  contentRef?: (element: HTMLDivElement | null) => void;
}) {
  const harness = chat.harness.name;
  const structuralParts = partsDeltaRoot(parts);
  const harnesses = useMemo(() => turnHarnesses(items), [items]);
  // The value moves only when what it says does, so rows are not drawn again.
  const itemsForFacts = textDeltaRoot(items);
  const handoverSaid = useMemo(
    () => handoverFacts(itemsForFacts),
    [itemsForFacts],
  );
  const recoveryActions = useMemo(
    () => recoveryActionsByTurn(structuralParts),
    [structuralParts],
  );
  const readOnly = readOnlyView || chat.retention === "trashed";
  const client = useChatClient();
  const searchable = useRef<HTMLDivElement>(null);
  const connectContent = useCallback(
    (element: HTMLDivElement | null) => {
      searchable.current = element;
      contentRef?.(element);
    },
    [contentRef],
  );
  const { jump } = useReading();
  const selectedMatch = useChatSearchMarks(searchable, parts, jump);
  const stepAnchor = revealStep?.step;
  const revealed = (() => {
    if (!stepAnchor) return;
    for (const part of parts) {
      if (part.kind !== "turn") continue;
      for (const block of part.turn.blocks) {
        if (block.kind !== "stretch") continue;
        const row = block.rows.find(
          (row) =>
            row.kind === "step" && row.step.sourceKeys?.includes(stepAnchor),
        );
        if (row)
          return {
            anchor: row.key,
            occurrence: 0,
            turn: part.turn.key,
            stretch: block.key,
          };
      }
    }
    return { anchor: stepAnchor, occurrence: 0 };
  })();
  const revealedAnchor = revealed?.anchor;
  const jumpedStep = useRef<typeof revealStep>(undefined);
  useLayoutEffect(() => {
    if (!revealStep || !revealedAnchor || jumpedStep.current === revealStep)
      return;
    const row = Array.from(
      searchable.current?.querySelectorAll<HTMLElement>("[data-chat-search]") ??
        [],
    ).find((element) => element.dataset.chatSearch === revealedAnchor);
    if (!row) return;
    jumpedStep.current = revealStep;
    row.tabIndex = -1;
    row.focus({ preventScroll: true });
    if (jump) jump(row);
    else row.scrollIntoView?.({ block: "center" });
  }, [revealStep, revealedAnchor, jump]);
  const revealedMatch = selectedMatch ?? revealed;
  const chatId = chat.id;
  const gitChat = useMemo<Pick<ChatState, "id" | "folder" | "activity">>(
    () => ({ id: chat.id, folder: chat.folder, activity: chat.activity }),
    [chat.id, chat.folder, chat.activity],
  );
  const folder = chat.folder.name;
  const folderPath = chat.folder.path;
  const missing = chat.folder.missing;
  const preview = actions.openPreview;
  const fileItems = useRef(items);
  useLayoutEffect(() => {
    fileItems.current = items;
  }, [items]);
  const files = useMemo(
    () => ({
      folder,
      chatId,
      ...(!missing && { folderPath }),
      ...(preview && { preview }),
      linkedFiles: (source: string) =>
        linkedMessageFiles(source, fileItems.current),
      // With the folder missing there is nothing to open.
      ...(!missing && {
        open: (path: string) => client.openFile(chatId, path),
      }),
      output: (toolId: string) => client.stepOutput(chatId, toolId),
    }),
    [client, chatId, folder, folderPath, missing, preview],
  );
  // Every chat change brings new arrays; the value moves only when the links
  // read differently, so the rows reading them are not drawn again.
  const linksKey = useMemo(
    () =>
      JSON.stringify({
        links: chat.links,
        trashed: chat.trashed_links,
      }),
    [chat.links, chat.trashed_links],
  );
  const sentLinks = useMemo(
    () => JSON.parse(linksKey) as { links: LinkedRecord[]; trashed: string[] },
    [linksKey],
  );
  const visible = useContext(ChatPresentationVisible);
  const arrivalKeys = useMemo(
    () =>
      structuralParts.flatMap((part) => {
        if (part.kind !== "turn")
          return part.kind === "item" ? [part.item.id] : [];
        const receipt = connectorReceipt(part.turn);
        return [
          ...part.turn.rows.map((row) => row.key),
          ...(part.turn.final ? [part.turn.final.id] : []),
          ...(receipt
            ? [receipt.id, ...receipt.rows.map((row) => row.id)]
            : []),
        ];
      }),
    [structuralParts],
  );
  const arrivals = useArrivals(
    chat.id,
    arrivalKeys,
    chat.catching_up || !visible,
  );
  // Only sub-agents run after the reply: the strip is the live signal, not a working line.
  const turnOn = turnRuns(chat);
  const working = chat.activity === "working" && turnOn;
  const opening = working && Boolean(chat.opening);
  const rawWaiting = steersAwaitingRead(items, working);
  const waitingKey = rawWaiting.size > 0 ? [...rawWaiting].join("\0") : "";
  const waiting = useMemo(
    () => (waitingKey ? new Set(waitingKey.split("\0")) : EMPTY_STRING_SET),
    [waitingKey],
  );
  const {
    queue,
    activity,
    steering,
    editable_message_ids: editableList,
  } = chat;
  const queueKey = useMemo(
    () => (queue.length > 0 ? JSON.stringify(queue) : ""),
    [queue],
  );
  const stableQueue = useMemo(
    () =>
      queueKey ? (JSON.parse(queueKey) as ChatState["queue"]) : EMPTY_QUEUE,
    [queueKey],
  );
  const {
    available: steeringAvailable,
    images_refused: steeringImagesRefused,
    effect: steeringEffect,
    interrupts_tools: steeringInterruptsTools,
  } = steering;
  const stableSteering = useMemo<ChatState["steering"]>(
    () => ({
      available: steeringAvailable,
      ...(steeringImagesRefused !== undefined && {
        images_refused: steeringImagesRefused,
      }),
      ...(steeringEffect !== undefined && { effect: steeringEffect }),
      ...(steeringInterruptsTools !== undefined && {
        interrupts_tools: steeringInterruptsTools,
      }),
    }),
    [
      steeringAvailable,
      steeringImagesRefused,
      steeringEffect,
      steeringInterruptsTools,
    ],
  );
  const itemsRoot = textDeltaRoot(items);
  const needsConnectorNames = useMemo(
    () =>
      itemsRoot.some(
        (item) =>
          item.kind === "steps" &&
          item.steps.some((step) =>
            step.ticketd?.[0]?.connector?.startsWith("plugin:"),
          ),
      ),
    [itemsRoot],
  );
  const { names: connectorNames, logos: connectorLogos } =
    useInstalledConnectorNames(chatId, needsConnectorNames);
  const userIds = useMemo(
    () =>
      itemsRoot
        .filter((item) => item.kind === "user")
        .map((item) => item.id)
        .join(),
    [itemsRoot],
  );
  const shared = useSharedNotes(client, chat.id, userIds);
  const notes = useMemo(
    () => new Map(shared?.map((each) => [each.message_id, each.notes])),
    [shared],
  );
  const sentDesigns = useSentDesigns(client, chat.id, userIds);
  const designs = useMemo(
    () => new Map(sentDesigns?.map((each) => [each.message_id, each])),
    [sentDesigns],
  );
  const editableKey =
    readOnly || !editableList?.length ? "" : editableList.join("\0");
  const editable = useMemo(
    () => (editableKey ? new Set(editableKey.split("\0")) : EMPTY_STRING_SET),
    [editableKey],
  );
  const userMessages = useMemo(
    () => ({
      opening,
      waiting,
      harness,
      interruptsTools: steeringInterruptsTools === true,
      chat: { queue: stableQueue, activity, steering: stableSteering },
      notes,
      designs,
      editable,
      ...(onEditMessage && !readOnly && { onEditMessage }),
    }),
    [
      opening,
      waiting,
      harness,
      steeringInterruptsTools,
      stableQueue,
      activity,
      stableSteering,
      editable,
      onEditMessage,
      readOnly,
      notes,
      designs,
    ],
  );
  const subAgentBranch = useMemo(
    () =>
      agentBranches(chat.sub_agents, requests ?? EMPTY_TRANSCRIPT_REQUESTS)
        .branchOf,
    [chat.sub_agents, requests],
  );
  const besideBoard = useContext(BoardChatContext);
  useEffect(
    () => besideBoard?.opened(chat.harness.id),
    [besideBoard, chat.harness.id],
  );
  const quoteSource = useMemo(
    () => ({ chatId: chat.id, source: chat.title || harness }),
    [chat.id, chat.title, harness],
  );
  const sendToChat = useMemo<SendToChatHandler | undefined>(() => {
    if (readOnly || !chat.has_composer) return undefined;
    return (prompt) => {
      const draft = draftOf(client, chat.id);
      if (draft.locked()) return;
      const current = draft.snapshot().text;
      const next = current.trim()
        ? `${current.trimEnd()}\n\n${prompt}`
        : prompt;
      draft.setText(next, draft.snapshot().tokens);
      document
        .querySelector<HTMLTextAreaElement>(".chat-composer textarea")
        ?.focus();
    };
  }, [client, chat.id, chat.has_composer, readOnly]);
  if (picked)
    return (
      <div className="chat-col" ref={connectContent}>
        {lead}
        {items.map(
          (item) =>
            (item.kind === "user" || item.kind === "response") && (
              <div key={item.id} className="chat-pickrow" data-anchor={item.id}>
                {canPickHistoryMessage(item) && (
                  <input
                    type="checkbox"
                    checked={picked.has(item.id)}
                    disabled={pickDisabled}
                    aria-label={
                      item.kind === "user"
                        ? `Include your message: ${excerpt(item.text)}`
                        : `Include the reply: ${excerpt(item.text)}`
                    }
                    onChange={(event) =>
                      onPick?.(item.id, event.target.checked)
                    }
                  />
                )}
                <div>
                  <Item
                    item={item}
                    harness={harnesses.get(item.turn_id ?? "")?.name ?? harness}
                    readOnly
                    actions={actions}
                  />
                </div>
              </div>
            ),
        )}
      </div>
    );
  const live = !chat.catching_up;
  const stepRuns = parts.some(
    (part) =>
      part.kind === "turn" &&
      part.turn.live &&
      part.turn.rows.some(
        (row) =>
          (row.kind === "step" && row.step.state === "running") ||
          (row.kind === "reasoning" && row.item.state === "running"),
      ),
  );
  // Words are streaming in now: the newest thing in the Chat is a response still arriving.
  const newest = lastOf(items, (item) => item.kind !== "turn");
  const writing = newest?.kind === "response" && newest.state === "streaming";
  const waitingOnForegroundAgent = parts.some(
    (part) =>
      part.kind === "turn" &&
      part.turn.live &&
      part.turn.rows.some((row) => {
        if (row.kind !== "sub_agent" || row.item.status !== "running")
          return false;
        const record = chat.sub_agents.find(
          (one) => one.id === row.item.sub_agent,
        );
        return !record?.background;
      }),
  );
  const empty = items.length === 0 && !chat.catching_up && !isLive(chat);
  const lastAnswerPart = lastOf(
    parts,
    (part) =>
      (part.kind === "turn" && Boolean(part.turn.final)) ||
      (part.kind === "item" && part.item.kind === "response"),
  );
  const latestAnswerId =
    lastAnswerPart?.kind === "turn"
      ? lastAnswerPart.turn.final?.id
      : lastAnswerPart?.kind === "item"
        ? lastAnswerPart.item.id
        : undefined;
  const transcript = (
    <ArrivalsContext value={arrivals}>
      <SubAgentsContext value={subAgentBranch}>
        <ChatQuoteContext.Provider value={quoteSource}>
          <ChatFilesContext.Provider value={files}>
            <SentLinksContext.Provider value={sentLinks}>
              <ChatSendToChatProvider value={sendToChat}>
                <UserMessageContext.Provider value={userMessages}>
                  <div className="chat-col" ref={connectContent}>
                    {empty && !readOnly && (
                      <p className="chat-empty">Say what you want done.</p>
                    )}
                    {lead}
                    {(() => {
                      const partNodes = parts.map((part) => {
                        if (part.kind === "divider")
                          return (
                            <div
                              key={part.key}
                              className="chat-line chat-note chat-run-divider"
                              role="separator"
                              aria-label={part.label}
                              data-anchor={part.key}
                            >
                              <RotateCcw size={16} aria-hidden />
                              <span>{part.label}</span>
                            </div>
                          );
                        if (part.kind === "started")
                          return (
                            <StartedLine
                              key={part.key}
                              by={
                                part.by === "ticketd" ||
                                part.by === "ticketd_continue"
                                  ? "ticketd"
                                  : (part.harness?.name ?? harness)
                              }
                              continued={part.by === "ticketd_continue"}
                              afterLimit={part.afterLimit}
                              finished={
                                part.by === "ticketd" ||
                                part.subAgent !== undefined
                              }
                              agent={chat.sub_agents.find(
                                (one) => one.id === part.subAgent,
                              )}
                              opener={part.key}
                              onOpen={actions.showSubAgent}
                            />
                          );
                        const hasArrival =
                          arrival !== undefined &&
                          (part.kind === "turn"
                            ? part.turn.ids.includes(arrival.from)
                            : part.item.id === arrival.from);
                        const inside =
                          hasArrival &&
                          part.kind === "turn" &&
                          part.turn.ids.includes(arrival.seen ?? "");
                        const marker = hasArrival && (
                          <NewMarker
                            key="new"
                            markerRef={markerRef ?? null}
                            arrival={arrival}
                            finished={inside && arrival.finished}
                          />
                        );
                        return part.kind === "turn" ? (
                          <Fragment key={part.turn.key}>
                            {!inside && marker}
                            <TurnView
                              turn={part.turn}
                              arrival={
                                inside
                                  ? { ids: arrival.ids, line: marker }
                                  : undefined
                              }
                              chat={gitChat}
                              chatId={chat.id}
                              harness={part.turn.harness?.name ?? harness}
                              readOnly={readOnly}
                              actions={actions}
                              live={live}
                              alwaysOpen={alwaysOpenTurns}
                              recoveryActions={
                                recoveryActions.get(part.turn.key) ??
                                noRecoveryActions
                              }
                              isLatestAnswer={
                                part.turn.final?.id !== undefined &&
                                part.turn.final.id === latestAnswerId
                              }
                              searched={
                                revealedMatch?.turn === part.turn.key
                                  ? revealedMatch
                                  : undefined
                              }
                            />
                          </Fragment>
                        ) : (
                          <Fragment key={part.item.id}>
                            {marker}
                            <div
                              className="chat-part"
                              data-kind={part.item.kind}
                              data-anchor={part.item.id}
                              data-chat-jump={part.item.id}
                              data-seen={part.item.id}
                            >
                              <Item
                                item={part.item}
                                harness={
                                  harnesses.get(part.item.turn_id ?? "")
                                    ?.name ?? harness
                                }
                                readOnly={readOnly}
                                actions={actions}
                              />
                            </div>
                          </Fragment>
                        );
                      });
                      return partsId ? (
                        <div id={partsId}>{partNodes}</div>
                      ) : (
                        partNodes
                      );
                    })()}
                    {trail}
                    {chat.catching_up && (
                      <>
                        <div
                          className="chat-skel chat-skel-long"
                          aria-hidden="true"
                        />
                        <div
                          className="chat-skel chat-skel-short"
                          aria-hidden="true"
                        />
                      </>
                    )}
                    {chat.catching_up ? (
                      <WorkingLine label="Catching up…" />
                    ) : chat.activity === "waiting" && turnOn ? (
                      !requestVisible && (
                        <WorkingLine label="Waiting for you" spinner={false} />
                      )
                    ) : working && chat.stopping ? (
                      <WorkingLine label="Stopping…" spinner={!stepRuns} />
                    ) : working && chat.opening ? (
                      <WorkingLine
                        key="opening"
                        label={
                          chat.opening === "resume"
                            ? `Resuming the ${harness} session…`
                            : `Starting ${harness}…`
                        }
                        fromShown
                      />
                    ) : // After an unconfirmed stop the open turn row and the notice say it.
                    working &&
                      !parts.some(
                        (part) => part.kind === "turn" && part.turn.unconfirmed,
                      ) ? (
                      <BetweenSteps
                        running={
                          stepRuns || (waitingOnForegroundAgent && !writing)
                        }
                      >
                        {writing ? (
                          // Words are arriving: the one live line says so, with its own clock.
                          <WorkingLine
                            key="writing"
                            label="Writing"
                            fromShown
                          />
                        ) : waitingOnForegroundAgent ? null : chat.doing && // Foreground sub-agent holds the turn: no second line; background sub-agents run beside the main agent.
                          !(workingName && chat.doing.label === "Working") ? (
                          <WorkingLine
                            label={chat.doing.label}
                            since={chat.doing.since}
                            items={items}
                          />
                        ) : (
                          <WorkingLine
                            label={
                              workingName
                                ? `${workingName} is working…`
                                : "Working…"
                            }
                          />
                        )}
                      </BetweenSteps>
                    ) : (
                      // While a step row holds the spinner the line's place is kept,
                      // so the end of the transcript does not bounce between rows.
                      working && <WorkingSlot />
                    )}
                  </div>
                </UserMessageContext.Provider>
              </ChatSendToChatProvider>
            </SentLinksContext.Provider>
          </ChatFilesContext.Provider>
        </ChatQuoteContext.Provider>
      </SubAgentsContext>
    </ArrivalsContext>
  );
  return (
    <ConnectorNamesContext value={connectorNames}>
      <ConnectorLogosContext value={connectorLogos}>
        <HandoverTranscriptContext value={handoverSaid}>
          {transcript}
        </HandoverTranscriptContext>
      </ConnectorLogosContext>
    </ConnectorNamesContext>
  );
});
