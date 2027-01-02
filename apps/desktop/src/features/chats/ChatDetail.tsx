import { AgentFace } from "@/features/agents/AgentFace";
import { AgentSourceComments } from "@/features/chats/AgentSourceQuote";
import {
  useAgentRecords,
  useAskedPlace,
} from "@/features/chats/use-agent-records";
import type { AgentWork } from "@/lib/api/agent-work";
import "./chat-navigation.css";
import type { ArtifactTabRequest } from "@/features/artifacts/chat/artifact-open";
import "@/features/chats/chats.css";
import { ArtifactTabLinks } from "@/features/artifacts/chat/ArtifactTabLinks";
import { openArtifactTab } from "@/features/artifacts/chat/open-artifact-tab";
import {
  Fragment,
  memo,
  useCallback,
  useContext,
  useDeferredValue,
  useEffect,
  useEffectEvent,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
} from "react";
import { useSteady } from "@/lib/steady";
import { useWaitingDelay } from "@/lib/waiting";
import {
  ArrowUpRight,
  Check,
  ChevronDown,
  Clock,
  Copy,
  Pencil,
  Trash2,
  UserRound,
  X,
} from "@/lib/icons";
import { Spinner } from "@/components/ui/spinner";
import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { ChatUsageProblem } from "@/features/sync-status/AgentUsageSummary";
import { useTrackedCodexAccounts } from "@/features/chats/harness-store";
import {
  FailureAlert,
  FailureDetails,
  FailureState,
} from "@/components/ui/failure-alert";
import { Tooltip } from "@/components/ui/tooltip";
import { Appear, Presence } from "@/components/ui/motion";
import { StatusDot } from "@/components/ui/status-dot";
import { type BesideTicketProps } from "@/features/chats/ChatArtifactInspector";
import { MIN_NEW_DESIGN_CHAT_WIDTH } from "@/features/artifacts/new-design/new-design-tab";
import { ChatTabsPanel } from "@/features/chats/ChatTabsPanel";
import { NewDesignHoldForTab } from "@/features/artifacts/new-design/NewDesignHold";
import { ChatPresentationVisible } from "@/features/chats/use-arrivals";
import type {
  InspectorComposerBridge,
  InspectorComposerBridgeStore,
} from "@/features/chats/ChatFloatingComposer";
import { RightChatSidebar } from "@/features/chats/RightChatSidebar";
import type { AgentTreeState } from "@/features/chats/SubAgentTree";
import { SubAgentPicturesContext } from "@/features/chats/sub-agent-context";
import { stepScreenshots } from "@/features/chats/step-screenshots";
import {
  MainObjectDocumentNavigationProvider,
  MIN_MAIN_WIDTH,
  clampTabsPanelWidth,
  isDetailsDockedPopover,
  readTabsPanelWidth,
  remainingMainWidth,
  useMainObjectPanelState,
  useMainObjectTabs,
  useOptionalMainObjectTabs,
  type MainObjectDocumentOpener,
} from "@/features/tabs";
import {
  openBrowserTab,
  terminalShortcuts,
} from "@/features/tabs/owner-tabs-runtime";
import { useOwnerTerminals } from "@/features/tabs/terminal";
import { useTabsPanelShown } from "@/features/tabs/use-record-tabs-layout";
import { useTabsShortcuts } from "@/features/tabs/use-tabs-shortcuts";
import { WebLinkNavigationProvider } from "@/features/tabs/web-link-routing";
import type { MainObjectOwner } from "@/lib/api/terminal";
import { ChatOutlineRail } from "@/features/chats/ChatOutlineRail";
import { ChatSearchBar } from "@/features/chats/ChatSearchBar";
import {
  codexSignInFeedback,
  useCodexSignIn,
} from "@/features/chats/use-codex-sign-in";
import {
  turnOutline,
  type OutlineAgent,
  type OutlineTurn,
} from "@/features/chats/chat-transcript-tools";
import {
  ChatSearchContext,
  useChatSearch,
} from "@/features/chats/use-chat-search";
import { useChatFileDrop } from "@/features/chats/use-chat-file-drop";
import { matchesShortcut, shortcutLabel } from "@/lib/shortcuts";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  useStatusLine,
  useStatusLineAbove,
} from "@/components/ui/use-status-line";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import {
  AllTicketsNavigation,
  TicketNavigation,
} from "@/features/tickets/navigation";
import {
  mainObjectKey,
  readDetailsPreference,
  writeDetailsPreference,
  type RecordClickOptions,
} from "@/features/tabs";
import { ofTotal } from "@/lib/format";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { useCopy } from "@/components/ui/use-copy";
import { workspaceClient } from "@/lib/api/workspace";
import { PathText } from "@/components/ui/path-text";
import { withoutVerbatim } from "@/lib/paths";
import { ActivityDock, ChatQueueSection } from "@/features/chats/ActivityDock";
import { focusFirstChoice } from "@/features/chats/dock-focus";
import { DockSlot } from "@/features/chats/DockSlot";
import {
  ChatError,
  useChatClient,
  type ChatAttachment,
  type ChatClient,
  type ChatSnapshot,
  type ChatState,
  type LinkRef,
  type LinkedRecord,
  type Problem,
  type QueueEditSave,
  type QueueEditStatus,
  type RequestAnswer,
  type ItemOf,
  type StepPicture,
  type SubAgent,
  type TranscriptItem,
  type ViewResponse,
} from "@/features/chats/client";
import { REQUEST_CLOSED } from "@/features/chats/use-request-answer";
import {
  BackgroundTasksContext,
  type BackgroundTasks,
} from "./background-task-context";
import {
  clickedFileTarget,
  CurrentFileOpener,
  focusChatFilePreview,
  type ClickedResult,
  type OpenChatFile,
} from "./chat-file-tabs";
import { releaseFileTab } from "@/features/tabs/owner-tabs";
import { ChatBreadcrumbs } from "@/features/chats/ChatBreadcrumbs";
import {
  ChatActionsMenu,
  ChatPaneMenu,
} from "@/features/chats/ChatActionsMenu";
import { ChatFolderChoices } from "@/features/chats/ChatFolderChoices";
import { ChatContext, ContextCount } from "@/features/chats/ChatContext";
import { ComposerControls } from "@/features/chats/ComposerControls";
import {
  labelOf,
  settingLine,
  shownOf,
  resolvedModel,
  useCodexCommands,
  type AskedChange,
} from "@/features/chats/composer-settings";
import { codexSkillSearch } from "@/features/chats/composer-skills";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { linksOf } from "@/features/chats/composer-mentions";
import { Composer } from "@/features/chats/Composer";
import {
  ComposerAttachments,
  type ChatAttachmentInput,
} from "@/features/chats/composer-attachments";
import {
  AddressedContext,
  TurnRecipientContext,
} from "@/features/chats/recipient-context";
import {
  addressedItems,
  onlyAgent,
  type ChatAgents,
  type ComposerContext,
} from "@/features/chats/recipient";
import { useChatAgents } from "@/features/chats/use-chat-agents";
import {
  AgentChatContext,
  type HomeAgent,
} from "@/features/chats/agent-chat-context";
import { agentIssue, type AgentIssue } from "@/features/chats/agent-issue";
import { AgentSettingsMenu } from "@/features/chats/AgentSettingsMenu";
import { ContinuedLink } from "@/features/chats/ContinuedLink";
import { useAgentChatParts } from "@/features/chats/agent-chat-parts";
import type { ComposerMentions } from "@/features/chats/ComposerField";
import { ComposerQuotes } from "@/features/chats/ComposerQuote";
import {
  arrivalFailures,
  arrivals,
  ComposerDraft,
  draftOf,
  type SaveResult,
} from "@/features/chats/drafts";
import { HandoverChatContext } from "@/features/chats/handover/chat-context";
import {
  HeldMessages,
  HeldReplyStatus,
  PrivateReplies,
} from "@/features/chats/handover/Afterwards";
import {
  HandOffRows,
  SwitchHarnessButton,
} from "@/features/chats/handover/HandoverMenu";
import { useChatHandover } from "@/features/chats/handover/use-chat-handover";
import { useContinuePrefill } from "@/features/chats/handover/use-continue-prefill";
import {
  clearQuotes,
  isComment,
  quoteDraft,
  quoteLinks,
  quotedMessage,
  requireCurrentCommentDraft,
  useQuotes,
} from "@/features/chats/quotes";
import { LineCommentSendError } from "./comment-anchors";
import { prepareCommentSend } from "./prepare-comment-send";
import { LineCommentRecipient } from "./line-comment-rows";
import { ResumeDialog, SaveDocumentDialog } from "@/features/chats/dialogs";
import { chatFailure, type ChatFailureNotice } from "@/features/chats/failure";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  lastAsk,
  lastUserMessageText,
  runningPlan,
} from "@/features/chats/reports";
import { useNow } from "@/features/chats/use-now";
import { PlanPill } from "@/features/chats/TurnReports";
import { LinkPicker, RecordChip } from "@/features/chats/LinkPicker";
import {
  asStarting,
  canPickHistoryMessage,
  composerControls,
  lastOf,
  steerableQueued,
  composerPlaceholder,
  mainItems,
  transcriptArrival,
  transcriptReadIndex,
  requestAskerTitle,
  isDenyOption,
  isLive,
  runningAgents,
  stopWords,
  turnRuns,
  problemNotice,
  canScheduleContinue,
  continueButtonLabel,
  limitWhenLabel,
  scheduledContinueText,
  resetTime,
  requestLabel,
  turns,
  turnStatus,
  textDeltaRoot,
  partsDeltaRoot,
  visibleChatProblem,
  prioritizeRequest,
  shownRequestIndex,
  REQUEST_WAIT,
  type RequestSelection,
  type NoticeAction,
  type PendingRequest,
  type TranscriptPart,
  sentence,
} from "@/features/chats/model";
import {
  JumpToLatest,
  Transcript,
  EarlierMessages,
  type ShowSubAgent,
  type TranscriptActions,
} from "@/features/chats/Transcript";
import {
  ReadingContext,
  useTranscriptScroll,
} from "@/features/chats/use-transcript-scroll";
import {
  useChat,
  useChatRequests,
  type ChatHistoryRead,
} from "@/features/chats/use-chats";
import { SubAgentView } from "@/features/chats/SubAgentView";
import { RestartNotice } from "@/features/chats/SubAgentNotices";
import { WaitingCard, WaitingCardHead } from "@/features/chats/WaitingCard";
import { SubAgentStrip } from "@/features/chats/SubAgentStrip";
import type { CompactPopoverFocus } from "@/components/ui/use-compact-popover-focus";
import { BackgroundTaskPill } from "@/features/chats/BackgroundTaskPill";
import {
  detailsSignal,
  liveTasks,
  taskTitle,
} from "@/features/chats/background-tasks";
import { backKey } from "@/features/chats/sub-agent-words";
import { useBackLayer } from "@/lib/back-layers";
import {
  STRIP_OPENER,
  agentBranches,
  subAgentView,
  type AgentBranch,
} from "@/features/chats/sub-agents";
import { ReturnCrumb } from "@/components/ui/list-header";
import { BesideTicket } from "@/features/tickets/navigation";
import { useNarrowPane } from "@/features/tickets/useNarrowPane";

/**
 * Sets `code spans` of a notice's sentence in mono. A span that is `path` reads
 * as paths do elsewhere: one line, shortened in the middle. Punctuation right
 * after the path stays on the path's line, so a wrapped path never leaves a
 * line that starts with "." or ",".
 */
function NoticeText({ text, path }: { text: string; path?: string }) {
  const parts = text.split("`");
  const nodes: ReactNode[] = [];
  for (let index = 0; index < parts.length; index++) {
    const part = parts[index] ?? "";
    if (index % 2 === 0) {
      nodes.push(part);
    } else if (path && part === withoutVerbatim(path)) {
      const next = parts[index + 1] ?? "";
      const punctuation = /^[.,;:!?)]+/.exec(next)?.[0] ?? "";
      if (punctuation) parts[index + 1] = next.slice(punctuation.length);
      nodes.push(
        <span key={index} className="notice-path">
          <PathText path={path} layout="inline" />
          {punctuation}
        </span>,
      );
    } else {
      nodes.push(
        <code key={index} className="chat-mono">
          {part}
        </code>,
      );
    }
  }
  return nodes;
}

const EMPTY_REQUESTS: PendingRequest[] = [];
const EMPTY_ITEMS: TranscriptItem[] = [];
const EMPTY_BRANCHES: AgentBranch[] = [];
const EMPTY_OUTLINE: OutlineTurn[] = [];
const EMPTY_ADDRESSED = new Map<string, { id: string; name: string }>();

const MemoActivityDock = memo(ActivityDock);
const MemoComposer = memo(Composer);
const MemoChatQueueSection = memo(ChatQueueSection);
const MemoComposerControls = memo(ComposerControls);

function sameOutline(
  a: readonly OutlineTurn[],
  b: readonly OutlineTurn[],
): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    const x = a[i]!;
    const y = b[i]!;
    if (
      x.id !== y.id ||
      x.anchor !== y.anchor ||
      x.label !== y.label ||
      x.agents.length !== y.agents.length
    ) {
      return false;
    }
    for (let j = 0; j < x.agents.length; j += 1) {
      const ax = x.agents[j]!;
      const ay = y.agents[j]!;
      if (ax.id !== ay.id || ax.anchor !== ay.anchor || ax.label !== ay.label) {
        return false;
      }
    }
  }
  return true;
}

function sameRequests(
  a: readonly TranscriptItem[],
  b: readonly TranscriptItem[],
): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

function sameAddressed(
  a: ReadonlyMap<string, { id: string; name: string }>,
  b: ReadonlyMap<string, { id: string; name: string }>,
): boolean {
  if (a === b) return true;
  if (a.size !== b.size) return false;
  for (const [key, value] of a) {
    const other = b.get(key);
    if (!other || other.id !== value.id || other.name !== value.name) {
      return false;
    }
  }
  return true;
}

type ButtonAction = Exclude<NoticeAction, "help" | "pick-folder">;

const ACTION_LABEL: Record<ButtonAction, string> = {
  check: "Check again",
  continue: "Continue",
  "copy-command": "Copy command",
  resend: "Send again",
  discard: "Don't send",
  "start-fresh": "Start fresh",
  resume: "Resume in a fresh session…",
  stop: "Stop again",
};

/**
 * The one notice about a problem: what is wrong and what the person can do.
 * `flat` draws it as a section of a surface that already has the ring (the
 * Chat's tray, the picker popover): no fill, ring or radius of its own.
 */
export function ProblemNotice({
  problem,
  harness,
  onAction,
  resumeButton,
  folderPicker,
  alternativeAction,
  flat = false,
  inPicker = false,
  canStop = false,
  interrupted = false,
}: {
  problem: Problem;
  harness: string;
  onAction: (action: Exclude<ButtonAction, "copy-command">) => void;
  resumeButton?: Ref<HTMLButtonElement>;
  folderPicker?: ReactNode;
  alternativeAction?: ReactNode;
  flat?: boolean;
  inPicker?: boolean;
  /** Stop can still reach the agent. */
  canStop?: boolean;
  interrupted?: boolean;
}) {
  const notice = problemNotice(
    problem.path
      ? { ...problem, path: withoutVerbatim(problem.path) }
      : problem,
    harness,
  );
  const { copied, error, copy } = useCopy();
  const limitTick = useNow(
    !inPicker && problem.kind === "usage_limit" && problem.resets_at != null,
  );
  const canContinue = !inPicker && canScheduleContinue(problem, limitTick);
  const hasCommandBox = flat && Boolean(problem.command);
  const actionSize = inPicker ? "compact" : "sm";
  const copyLabel = inPicker ? "Copy" : ACTION_LABEL["copy-command"];
  const leadingActions: ("check" | "help" | "copy-command" | "discard")[] =
    canContinue
      ? ["check"]
      : notice.actions.filter(
          (action): action is "help" | "copy-command" | "discard" =>
            (action === "copy-command" && !hasCommandBox) ||
            action === "discard" ||
            (action === "help" && Boolean(problem.help_url)),
        );
  const trailingActions = canContinue
    ? (["continue"] as const)
    : notice.actions.filter(
        (
          action,
        ): action is Exclude<
          (typeof notice.actions)[number],
          "help" | "copy-command" | "discard"
        > =>
          action !== "help" &&
          action !== "copy-command" &&
          action !== "discard" &&
          (action !== "stop" || canStop),
      );
  const hasFooter =
    leadingActions.length > 0 ||
    trailingActions.length > 0 ||
    Boolean(alternativeAction || error);
  const limitWhen =
    canContinue && problem.resets_at != null
      ? limitWhenLabel(problem.resets_at, limitTick)
      : "";
  const limitReset =
    problem.kind === "usage_limit" ? resetTime(problem.resets_at) : "";
  const headerTime = limitWhen
    ? `Resets ${limitWhen}`
    : limitReset
      ? `Resets ${limitReset}`
      : undefined;
  const bodyText = canContinue
    ? problem.message?.trim() ||
      (problem.past
        ? "The last turn stopped there; your work so far is kept."
        : "Your work so far is kept.")
    : interrupted
      ? (problem.message ?? notice.body)
      : notice.body;
  const content = (
    <>
      {inPicker ? (
        <AlertTitle>{notice.title}</AlertTitle>
      ) : (
        <WaitingCardHead
          as="div"
          dataSlot="alert-title"
          className="ui-notice-title"
          title={notice.title}
          time={headerTime}
        />
      )}
      <AlertDescription>
        <NoticeText
          text={bodyText}
          {...(problem.path && { path: problem.path })}
        />
      </AlertDescription>
      {hasCommandBox && problem.command && (
        <div className="harness-cmd-box">
          <code>{problem.command}</code>
          <Button
            type="button"
            variant="ghost"
            size={inPicker ? "compact-caption" : "compact"}
            aria-label={
              inPicker && !copied ? ACTION_LABEL["copy-command"] : undefined
            }
            onClick={() => void copy("Command", problem.command ?? "")}
          >
            {copied ? <Check aria-hidden /> : <Copy aria-hidden />}
            <span>{copied ? "Copied" : copyLabel}</span>
          </Button>
        </div>
      )}
    </>
  );
  return (
    <Alert
      tone={notice.tone}
      flat={flat}
      data-wait-card={
        inPicker
          ? undefined
          : problem.kind === "usage_limit"
            ? "limit"
            : "notice"
      }
    >
      {inPicker ? (
        <div className="chat-harness-notice-content">{content}</div>
      ) : (
        content
      )}
      {hasFooter && (
        <AlertActions
          leading={
            leadingActions.length > 0 || alternativeAction || error ? (
              <>
                {alternativeAction}
                {leadingActions.map((action) =>
                  action === "help" ? (
                    <Button
                      key={action}
                      variant="ghost"
                      size={actionSize}
                      onClick={() =>
                        void workspaceClient
                          .openLink(problem.help_url ?? "")
                          .catch(() => {})
                      }
                    >
                      {notice.help} <ArrowUpRight aria-hidden />
                    </Button>
                  ) : action === "copy-command" ? (
                    <Button
                      key={action}
                      variant="ghost"
                      size={actionSize}
                      onClick={() =>
                        void copy("Command", problem.command ?? "")
                      }
                    >
                      {copied ? "Copied" : ACTION_LABEL[action]}
                    </Button>
                  ) : action === "check" ? (
                    <Button
                      key={action}
                      variant={
                        trailingActions.length > 0
                          ? "ghost"
                          : inPicker
                            ? "outline"
                            : "default"
                      }
                      size={actionSize}
                      onClick={() => onAction(action)}
                    >
                      {ACTION_LABEL[action]}
                    </Button>
                  ) : (
                    <Button
                      key={action}
                      variant="ghost"
                      size={actionSize}
                      onClick={() => onAction(action)}
                    >
                      {ACTION_LABEL[action]}
                    </Button>
                  ),
                )}
                {error && <span className="chat-fine">{error}</span>}
              </>
            ) : undefined
          }
          trailing={
            trailingActions.length > 0 ? (
              <>
                {trailingActions.map((action, index) =>
                  action === "pick-folder" ? (
                    <Fragment key={action}>{folderPicker}</Fragment>
                  ) : (
                    <Button
                      key={action}
                      variant={
                        index === trailingActions.length - 1
                          ? "default"
                          : "outline"
                      }
                      size={action === "stop" ? "compact" : actionSize}
                      ref={action === "resume" ? resumeButton : undefined}
                      onClick={() => onAction(action)}
                    >
                      {action === "continue" && problem.resets_at != null ? (
                        <>
                          <Clock aria-hidden />
                          {continueButtonLabel(problem.resets_at, limitTick)}
                        </>
                      ) : (
                        ACTION_LABEL[action]
                      )}
                    </Button>
                  ),
                )}
              </>
            ) : undefined
          }
        />
      )}
    </Alert>
  );
}

/** Narrow windows and high zoom fall back to the compact strip even before container measurement fires. */
const NARROW_LINKS_MEDIA = "(max-width: 560px)";

function useNarrowLinksViewport(): boolean {
  return useSyncExternalStore(
    (notify) => {
      if (
        typeof window === "undefined" ||
        typeof window.matchMedia !== "function"
      )
        return () => {};
      const media = window.matchMedia(NARROW_LINKS_MEDIA);
      media.addEventListener("change", notify);
      return () => media.removeEventListener("change", notify);
    },
    () =>
      typeof window !== "undefined" &&
      typeof window.matchMedia === "function" &&
      window.matchMedia(NARROW_LINKS_MEDIA).matches,
    () => false,
  );
}

/**
 * The first linked record and the number of additional links on one line.
 * The count opens the full list. With no links there is no row: the Chat
 * actions menu links one.
 */
function LinkedRecords({
  chat,
  asOf,
  scrolled,
  onFailure,
}: {
  chat: ChatState;
  asOf?: string | undefined;
  /** The transcript is scrolled under the strip: its boundary shows. */
  scrolled: boolean;
  onFailure: (failure: ChatFailureNotice | null) => void;
}) {
  const client = useChatClient();
  const [firstLink] = chat.links;
  const settle = (name: string, action: () => Promise<void>): void =>
    void action().then(
      () => onFailure(null),
      (reason: unknown) =>
        onFailure(chatFailure(reason, name, () => settle(name, action))),
    );
  const statusLine = useStatusLine();
  const remove = (record: LinkedRecord) =>
    settle(`remove the link to ${record.title}`, async () => {
      const link = { kind: record.kind, id: record.id };
      await client.removeLink(chat.id, link);
      // Undo links it again; the host's own relinking rules apply to it as to any link.
      statusLine.show({
        message: `Removed the link to ${record.kind === "ticket" ? record.reference : record.title}`,
        undo: () => client.addLink(chat.id, link),
      });
    });
  const add = (record: LinkedRecord) =>
    settle(`link ${record.title}`, () =>
      client.addLink(chat.id, { kind: record.kind, id: record.id }),
    );
  if (!firstLink) return null;
  return (
    <div className="chat-linked" data-scrolled={scrolled ? "" : undefined}>
      <div role="group" aria-label="Linked records">
        <RecordChip
          record={firstLink}
          backLabel={`Back to ${chat.title}`}
          chatTitle={chat.title}
          onRemove={() => remove(firstLink)}
        />
        <ChatContext
          chat={chat}
          asOf={asOf}
          compact
          inStrip
          onFailure={onFailure}
        />
        <span className="chat-linked-separator" aria-hidden>
          ·
        </span>
        <LinkPicker linked={chat.links} onPick={add} withLabel />
      </div>
    </div>
  );
}

const queueRequestKey = (
  outgoingText: string,
  outgoingLinks: LinkRef[],
  draft: ReturnType<ComposerDraft["snapshot"]>,
  messageIds = draft.queueEdits,
  pictures: unknown[] = [],
) =>
  JSON.stringify({
    outgoingText,
    outgoingLinks,
    // A ready attachment's item ID owns its immutable captured bytes.
    attachmentIds: draft.items.map((item) => item.id),
    messageIds,
    recipient: draft.recipient?.id,
    ...(draft.skipped.length && { excluded: draft.skipped }),
    ...(draft.notes.length && { notes: draft.notes }),
    ...(pictures.length && { pictures }),
  });

/**
 * Queues a removed message again for whoever it was for, leaving out what it did.
 * Read now, so words meant for an Agent are never queued for anyone else.
 */
async function queueAgain(
  client: ChatClient,
  chatId: string,
  queuedId: string,
  text: string,
) {
  const agents = await client.agents?.(chatId);
  const recipient = agents?.inputs.find(
    (input) => input.message_id === queuedId,
  )?.agent_id;
  const excluded = agents?.skipped?.find(
    (skip) => skip.message_id === queuedId,
  )?.excluded;
  if (recipient || excluded)
    await client.queue(
      chatId,
      text,
      undefined,
      undefined,
      undefined,
      recipient,
      excluded,
    );
  else await client.queue(chatId, text);
}

const previousSave =
  "The earlier message was already saved. Your edited draft is ready to send.";

const isMessage = (item: TranscriptItem) =>
  item.kind === "user" || item.kind === "response";

/** What takes an Esc before the Chat does: menus, popovers, dialogs, pickers. */
const LAYER =
  '[role="menu"], [role="dialog"], [role="alertdialog"], [role="listbox"]';
/** An Esc this soon after one that closed a layer never stops the turn. */
const ESC_AFTER_LAYER_MS = 1000;
/** How long scrolling pauses before what was read through is kept. */
const READ_THROUGH_MS = 250;

function AdoptQueueEdit({ adopt }: { adopt: () => void }) {
  const adopted = useEffectEvent(adopt);
  useLayoutEffect(() => {
    // Commit the entire locked draft and let the composer paint it before
    // acknowledging custody. A pane that leaves first cannot withdraw the queue.
    let frame = window.requestAnimationFrame(() => {
      frame = window.requestAnimationFrame(() => adopted());
    });
    return () => window.cancelAnimationFrame(frame);
  }, []);
  return null;
}

type ComposerBridgeControl = ReturnType<typeof createInspectorComposerBridge>;

function createInspectorComposerBridge() {
  type BridgeHandlers = Pick<
    InspectorComposerBridge,
    "onSend" | "onQueue" | "onStop" | "onChangeSetting"
  >;
  type BridgeState = Pick<
    InspectorComposerBridge,
    | "answering"
    | "answeringQuestion"
    | "questionPending"
    | "denied"
    | "stopping"
    | "accountNotice"
    | "agents"
    | "context"
    | "handoff"
  >;
  let handlers: BridgeHandlers | null = null;
  let current: InspectorComposerBridge | null = null;
  const listeners = new Set<() => void>();
  const onSend: InspectorComposerBridge["onSend"] = (...args) =>
    handlers!.onSend(...args);
  const onQueue: InspectorComposerBridge["onQueue"] = (...args) =>
    handlers!.onQueue(...args);
  const onStop = () => handlers?.onStop?.();
  const onChangeSetting: InspectorComposerBridge["onChangeSetting"] = (
    setting,
    value,
  ) => handlers!.onChangeSetting(setting, value);
  const inputRef: InspectorComposerBridgeStore["inputRef"] = { current: null };
  return {
    store: {
      inputRef,
      subscribe(listener: () => void) {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      snapshot: () => current,
    } satisfies InspectorComposerBridgeStore,
    set(nextHandlers: BridgeHandlers | null, state: BridgeState | null) {
      handlers = nextHandlers;
      if (!nextHandlers || !state) {
        if (current !== null) {
          current = null;
          for (const listener of listeners) listener();
        }
        return;
      }
      const hasStop = Boolean(nextHandlers.onStop);
      if (
        current &&
        current.answering === state.answering &&
        current.answeringQuestion === state.answeringQuestion &&
        current.questionPending === state.questionPending &&
        current.denied === state.denied &&
        current.stopping === state.stopping &&
        current.accountNotice === state.accountNotice &&
        current.context === state.context &&
        current.handoff === state.handoff &&
        current.agents?.agents === state.agents?.agents &&
        current.agents?.elsewhere === state.agents?.elsewhere &&
        Boolean(current.onStop) === hasStop
      ) {
        return;
      }
      current = {
        onSend,
        onQueue,
        ...(hasStop && { onStop }),
        onChangeSetting,
        ...state,
      };
      for (const listener of listeners) listener();
    },
  };
}

function isInspectorEditableTarget(target: EventTarget | null) {
  if (!(target instanceof Element)) return false;
  if (target.closest(".floating-composer-pill")) {
    return Boolean(
      target.closest(
        'input, select, [contenteditable]:not([contenteditable="false"])',
      ),
    );
  }
  return Boolean(
    target.closest(
      'input, textarea, select, [contenteditable]:not([contenteditable="false"]), .git-commit-drawer, .diff-comment-draft',
    ),
  );
}

function dispatchInspectorEscape(root: ParentNode | null) {
  const inspectorRoot = root?.querySelector<HTMLElement>(".chat-inspector");
  if (!inspectorRoot) return false;
  const escapeEvent = new CustomEvent("ticketd:inspector-escape", {
    cancelable: true,
  });
  return !inspectorRoot.dispatchEvent(escapeEvent);
}

function Conversation({
  snapshot,
  items,
  parts,
  chat,
  pendingRequests,
  historyControl,
  history,
  loadEarlier,
  focusRequest,
  requestTarget,
  messageTarget,
  pictureStep,
  onRequestsAnswered,
  notice,
  openSubAgent,
  showSubAgent,
  openPreview,
  searchClosedAt,
  showLinkedStrip,
  inspectorMaximized = false,
  composerBridge,
  onNewChat,
  onOpenChat,
  onBranched,
  visible,
  chatAgents,
  homeAgent,
  quote,
  onDiscussion,
  discussionId,
  openResultTicket,
}: {
  chatAgents: ChatAgents | undefined;
  homeAgent: HomeAgent | undefined;
  quote: ((place: AgentWork) => ReactNode) | undefined;
  onDiscussion: (() => void) | undefined;
  discussionId: string | undefined;
  openResultTicket: (reference: string) => void;
  snapshot: ChatSnapshot;
  items: TranscriptItem[];
  parts: TranscriptPart[];
  chat: ChatState;
  pendingRequests: PendingRequest[];
  historyControl: ReactNode;
  history: ChatHistoryRead | null;
  loadEarlier: () => void;
  focusRequest: boolean;
  requestTarget?: { id: string; n: number } | undefined;
  messageTarget?: { id: string; n: number } | undefined;
  pictureStep?: { step: string; owner: string | null } | undefined;
  onRequestsAnswered?: () => void;
  notice?: ReactNode;
  openSubAgent: (item: ItemOf<"sub_agent">, origin: HTMLElement) => void;
  showSubAgent: ShowSubAgent;
  openPreview: OpenChatFile;
  searchClosedAt: Readonly<{ current: number }>;
  /** Compact strip shown only when pane width <= 560px (T-UB711). */
  showLinkedStrip: boolean;
  inspectorMaximized?: boolean | undefined;
  composerBridge?: ComposerBridgeControl | undefined;
  onNewChat?: (() => void) | undefined;
  onOpenChat?:
    | ((
        chatId: string,
        messageId?: string,
        retention?: "active" | "archived" | "trashed",
      ) => void)
    | undefined;
  onBranched?: ((chatId: string) => void) | undefined;
  visible: boolean;
}) {
  const client = useChatClient();
  const beside = useContext(BesideTicket) !== null;
  const { chat: reported, items: all } = snapshot;
  const id = reported.id;
  const harness = reported.harness.name;
  const { requestChat } = useChatRequests();
  // Why text was carried into this Chat: a written sentence, said once.
  const [arrival, setArrival] = useState(() => arrivals.get(id) ?? "");
  const [arrivalFailure, setArrivalFailure] =
    useState<FailureDescription | null>(() => arrivalFailures.get(id) ?? null);
  const [failure, setFailure] = useState<ChatFailureNotice | null>(null);
  // Said once: the next time this Chat opens it starts without the reason.
  useEffect(() => {
    arrivals.delete(id);
    arrivalFailures.delete(id);
  }, [id]);
  const [resuming, setResuming] = useState(false);
  const [picked, setPicked] = useState<ReadonlySet<string> | null>(null);
  const [submittingPick, setSubmittingPick] = useState(false);
  const pickInFlight = useRef(false);
  const resumeButton = useRef<HTMLButtonElement>(null);
  const pickCancelButton = useRef<HTMLButtonElement>(null);
  const restorePickFocus = useRef(false);
  const [saving, setSaving] = useState<ViewResponse | ItemOf<"plan"> | null>(
    null,
  );
  // A save as a Document is said in the pane's status line, with Open (CH-33).
  const statusLine = useStatusLine();
  const openDocument = useContext(DocumentNavigation);
  // The strip of linked records shows its boundary once the transcript is
  // scrolled under it (CH-10).
  const [scrolled, setScrolled] = useState(false);
  /** A model, effort or permission change asked for here, until the next send. */
  const [asked, setAsked] = useState<AskedChange | null>(null);
  const changeLine = settingLine(reported, asked);
  /**
   * Runs a command; a refusal is said once, and the view keeps the host's
   * state. `name` says what did not happen: "send the message".
   */
  const run = <T,>(
    action: Promise<T>,
    name: string,
    retry?: () => void,
    retryRequiresSend = false,
  ) =>
    action.then(
      (result) => {
        setFailure(null);
        setArrival("");
        return result;
      },
      (reason: unknown) => {
        setFailure({
          ...chatFailure(reason, name, retry, {
            readable:
              reason instanceof LineCommentSendError ||
              (reason instanceof ChatError &&
                reason.code === "comment_changed"),
          }),
          retryRequiresSend,
        });
        throw reason;
      },
    );
  const quietly = (action: Promise<unknown>, name: string) =>
    void run(action, name).catch(() => {});
  // Filled in once the composer's draft is at hand, further down.
  const messageAgain = useRef<{
    send: (queuedId: string) => void;
    edit: (queuedId: string) => void;
  } | null>(null);
  const takesMessages = chat.has_composer && chat.retention !== "trashed";
  const actions = useMemo<TranscriptActions>(
    () => ({
      ...(takesMessages && {
        sendAgain: (queuedId: string) => messageAgain.current?.send(queuedId),
        editAgain: (queuedId: string) => messageAgain.current?.edit(queuedId),
      }),
      saveAsDocument: setSaving,
      savePlan: setSaving,
      openFile: (path) => client.openFile(id, path),
      exportAttachment: (file) => client.exportAttachment(id, file),
      openPreview,
      openSubAgent,
      showSubAgent,
    }),
    [client, id, openPreview, openSubAgent, showSubAgent, takesMessages],
  );
  const problem = visibleChatProblem(chat.problem, parts);
  /** Running only in this view so far: Stop waits for the host to know of the turn. */
  const unconfirmedStart = chat !== reported;
  const plan = runningPlan(items);
  const turnStartedAt = lastAsk(items);
  // What a Design sent is taken back and changed there, so ArrowUp passes over it.
  const recalledMessage = lastUserMessageText(
    items,
    chat.queue.filter((each) => each.from_design),
  );
  const messageBox = useRef<HTMLTextAreaElement>(null);
  const activeAccount =
    chat.harness.id === "codex" ? chat.codex_account : undefined;
  const accountId = activeAccount?.id;
  const trackedAccounts = useTrackedCodexAccounts(
    visible && accountId ? [accountId] : [],
  );
  const trackedAccount = accountId ? trackedAccounts.get(accountId) : undefined;
  const [accountReady, setAccountReady] = useState<boolean | null>();
  useEffect(() => {
    if (!accountId || !visible || client.trackCodexAccounts) return;
    let current = true;
    void client.codexAccountReady(accountId).then(
      (ready) => {
        if (current) setAccountReady(ready);
      },
      () => {},
    );
    return () => {
      current = false;
    };
  }, [accountId, client, visible]);
  const needsCodexSignIn = Boolean(
    accountId && problem?.kind === "not_signed_in",
  );
  const recovery = useCodexSignIn(async () => {
    await client.checkAgain(id);
    setAccountReady(true);
    const activeInput =
      composerBridge?.store.inputRef.current ?? messageBox.current;
    activeInput?.focus({ preventScroll: true });
  });
  const recoverAccount =
    recovery.busy ||
    needsCodexSignIn ||
    Boolean(
      accountId &&
      (client.trackCodexAccounts
        ? trackedAccount?.removed ||
          trackedAccount?.status?.status === "not_signed_in"
        : accountReady !== undefined && accountReady !== true),
    );
  const accountMissing = Boolean(
    accountId &&
    (client.trackCodexAccounts
      ? trackedAccount?.removed
      : accountReady === null),
  );
  const restoreChatId =
    accountMissing && activeAccount?.can_restore ? id : undefined;
  const accountName = activeAccount?.name ?? "System login";
  const accountNotice = recoverAccount ? (
    <Alert data-chat-account-recovery="" data-wait-card="notice">
      <WaitingCardHead
        as="div"
        dataSlot="alert-title"
        className="ui-notice-title"
        title={
          restoreChatId
            ? `${accountName} is missing on this device`
            : accountMissing
              ? `${accountName} was removed`
              : `${accountName} needs sign-in`
        }
      />
      <AlertDescription>
        {recovery.phase !== "idle" && recovery.phase !== "signed_in"
          ? codexSignInFeedback[recovery.phase]
          : restoreChatId
            ? "Sign in with the original Codex account to restore access to this Chat in this Workspace. Your history and draft stay here."
            : accountMissing
              ? "This Chat keeps its history and draft. Start a new Chat to use a different account."
              : `Sign in to ${accountName} to continue. Your draft stays here.`}
      </AlertDescription>
      <AlertActions
        leading={
          onNewChat ? (
            <Button type="button" size="sm" variant="ghost" onClick={onNewChat}>
              New Chat
            </Button>
          ) : undefined
        }
        trailing={
          !accountMissing || restoreChatId || recovery.busy ? (
            <Button
              type="button"
              size="sm"
              variant={recovery.busy ? "outline" : "default"}
              disabled={recovery.busy && !recovery.canCancel}
              onClick={() => {
                if (recovery.canCancel) void recovery.cancel();
                else void recovery.signIn(undefined, accountId, restoreChatId);
              }}
            >
              {recovery.busy
                ? "Cancel sign-in"
                : restoreChatId
                  ? "Restore account"
                  : recovery.phase === "idle" || recovery.phase === "signed_in"
                    ? "Sign in again"
                    : "Retry sign-in"}
            </Button>
          ) : undefined
        }
      />
    </Alert>
  ) : null;
  const cancelPicking = () => {
    if (pickInFlight.current) return;
    restorePickFocus.current = true;
    setPicked(null);
  };
  useLayoutEffect(() => {
    if (picked || !restorePickFocus.current) return;
    restorePickFocus.current = false;
    (resumeButton.current ?? messageBox.current)?.focus();
  }, [picked]);
  const retrySend = useRef<(() => void) | null>(null);
  const dock = useRef<HTMLDivElement>(null);
  // The transcript's items leave sub-agents' own out, so their requests are
  // read from the pending requests shared with ChatDetail.
  const agentRequests = useMemo(() => {
    if (pendingRequests.length === 0) return EMPTY_REQUESTS;
    const filtered = pendingRequests.filter((item) => Boolean(item.owner));
    return filtered.length === 0 ? EMPTY_REQUESTS : filtered;
  }, [pendingRequests]);
  const waitingAgents = useMemo(() => {
    const waits = new Map<string, string>();
    for (const item of agentRequests)
      // An approval is named first when one sub-agent has both.
      if (
        item.kind === "request" &&
        item.owner &&
        waits.get(item.owner) !== REQUEST_WAIT.approval
      )
        waits.set(item.owner, REQUEST_WAIT[item.request]);
    return waits;
  }, [agentRequests]);
  const [tray, setTray] = useState<HTMLDivElement | null>(null);
  // The pane's status line rises from the transcript, 8px above the tray, so
  // it never covers the composer's controls (DESIGN.md section 12).
  useStatusLineAbove(tray);
  // Opening a Chat whose opener left (a list row re-sorted, a pane swapped)
  // must not strand the keyboard on the page: the message box takes it.
  useEffect(() => {
    if (document.activeElement === document.body) messageBox.current?.focus();
  }, []);
  const stripFocus = useRef<CompactPopoverFocus>(null);
  const taskFocus = useRef<CompactPopoverFocus>(null);
  // The composer takes focus when the last live item and its pill disappear.
  useLayoutEffect(() => {
    const leftStrip = stripFocus.current !== null && runningAgents(chat) === 0;
    const leftTasks =
      taskFocus.current !== null && liveTasks(chat).length === 0;
    if (leftStrip) stripFocus.current = null;
    if (leftTasks) taskFocus.current = null;
    if (
      (leftStrip || leftTasks) &&
      (!document.activeElement || document.activeElement === document.body)
    )
      messageBox.current?.focus();
  });
  const [freshStarts, setFreshStarts] = useState(0);
  const handledFreshStart = useRef(0);
  const composerShown =
    chat.has_composer && !picked && chat.retention !== "trashed";
  useLayoutEffect(() => {
    if (!composerShown || freshStarts === handledFreshStart.current) return;
    handledFreshStart.current = freshStarts;
    // The recovery reply and the snapshot that mounts the box can arrive in
    // either order. Moving elsewhere while recovery runs keeps focus there.
    if (document.activeElement === document.body) messageBox.current?.focus();
  }, [composerShown, freshStarts]);
  const resumePicked = () => {
    if (!picked?.size || pickInFlight.current) return;
    pickInFlight.current = true;
    setSubmittingPick(true);
    void run(
      client.resume(id, { kind: "picked", ids: [...picked] }),
      "resume the Chat",
    )
      .then(() => {
        setPicked((current) => (current === picked ? null : current));
        setFreshStarts((count) => count + 1);
      })
      .catch(() => {})
      .finally(() => {
        pickInFlight.current = false;
        setSubmittingPick(false);
      });
  };
  const {
    quotes,
    remove: removeQuote,
    editComment,
    removePicture,
  } = useQuotes(id, true);
  const hasCommentDraft = quotes.some(isComment);
  const hasPictureComments = quotes.some((quote) => quote.picture);
  // A quote added from elsewhere puts the person in the box after it.
  const quoteCount = useRef(quotes.length);
  useEffect(() => {
    if (!inspectorMaximized && quotes.length > quoteCount.current) {
      messageBox.current?.focus();
    }
    quoteCount.current = quotes.length;
  }, [inspectorMaximized, quotes.length]);
  const folder = chat.folder;
  const codex = chat.harness.id === "codex";
  const permission = chat.settings?.permission;
  const { commands, openers: rawOpeners } = useCodexCommands(
    codex,
    Boolean(permission?.changeable && shownOf(permission)),
  );
  const { model: modelOpener, permission: permissionOpener } = rawOpeners;
  const openers = useMemo(
    () => ({ model: modelOpener, permission: permissionOpener }),
    [modelOpener, permissionOpener],
  );
  const { links, commands: reportedCommands } = chat;
  const agentParts = useAgentChatParts(chat, all, chatAgents, homeAgent);
  const allRoot = textDeltaRoot(all);
  const rawAddressed = useMemo(() => {
    const next = addressedItems(allRoot, chatAgents);
    return next.size === 0 ? EMPTY_ADDRESSED : next;
  }, [allRoot, chatAgents]);
  const [stableAddressed, setStableAddressed] = useState(EMPTY_ADDRESSED);
  const addressed = sameAddressed(stableAddressed, rawAddressed)
    ? stableAddressed
    : rawAddressed;
  if (addressed !== stableAddressed) {
    setStableAddressed(addressed);
  }
  // The running Turn answers whoever its latest input was for.
  const lastInput = lastOf(all, (item) => item.kind === "user");
  const turnAgent = (lastInput && addressed.get(lastInput.id)?.id) ?? null;
  // Once handed over, words that name nobody go to the Agent who took over.
  const turnRecipient = !turnRuns(chat)
    ? undefined
    : chat.agent_name && turnAgent === chatAgents?.answering?.id
      ? null
      : turnAgent;
  const mentions = useMemo<ComposerMentions>(
    () => ({
      agents: chatAgents?.choices,
      elsewhere: chatAgents?.elsewhere,
      records: (query) => client.searchRecords(query),
      linked: links,
      ...(!folder.missing && {
        folder: {
          name: folder.name,
          files: (query: string) => client.folderFiles(folder.path, query),
        },
      }),
      commands: reportedCommands.length ? reportedCommands : commands,
      skills:
        codex && !folder.missing
          ? codexSkillSearch(client, folder.path, chat.codex_account?.id)
          : undefined,
      harness,
    }),
    [
      chatAgents,
      client,
      links,
      reportedCommands,
      commands,
      codex,
      folder.missing,
      folder.name,
      folder.path,
      chat.codex_account?.id,
      harness,
    ],
  );
  const answeringAgent = chatAgents?.answering ?? null;
  const context = useMemo<ComposerContext | undefined>(
    () =>
      client.previewContext && {
        answering: answeringAgent,
        load: (recipient, text, mentioned, continues) =>
          // The words and links a send would save.
          client.previewContext?.({
            chatId: id,
            ...(recipient && { recipient }),
            ...(continues && { continues }),
            text: quotedMessage(quotes, text),
            links: [...mentioned, ...quoteLinks(quotes)],
          }) ?? Promise.resolve([]),
      },
    [client, id, quotes, answeringAgent],
  );
  // A sub-agent's request is answered here too until its view takes it.
  const requestTargetId = requestTarget?.id;
  const pending = useMemo(
    () =>
      pendingRequests.length === 0
        ? EMPTY_REQUESTS
        : prioritizeRequest(pendingRequests, requestTargetId),
    [pendingRequests, requestTargetId],
  );
  const discussion = Boolean(quote);
  const sourcePlace = useAskedPlace(discussionId);
  const [contextSlot, setContextSlot] = useState<HTMLElement | null>(null);
  const issue: AgentIssue = discussion
    ? agentIssue({
        chat,
        items: all,
        pending,
        name: chatAgents?.answering?.name ?? "The Agent",
        handle: chatAgents?.answering?.handle,
        client,
        run: (action, name) => quietly(action, name),
        answer: (requestId, response) => answer(requestId, response),
        drafts: draftOf(client, id).questions,
      })
    : {};
  // A request the card does not take is answered in the dock, by the composer.
  const paused =
    issue.paused ??
    (discussion && pending.length === 0 ? agentParts.paused : undefined);
  const interruptedRecovery =
    chat.activity === "interrupted" &&
    problem?.kind === "failed" &&
    problem.past === true;
  const pausedForAdvice = paused === "Interrupted" && interruptedRecovery;
  let newestAnswer: string | undefined;
  // Results wait for a running turn to end; an answer that broke has its card.
  if (discussion && chat.activity !== "failed" && !chat.turn_running)
    for (const item of items)
      if (item.kind === "response" && item.state === "complete")
        newestAnswer = item.id;
  const agentValue = agentParts.value;
  // Only a discussion's Chat adds to what its Agent parts read.
  const results = useMemo(
    () =>
      discussionId && onDiscussion && newestAnswer
        ? {
            discussionId,
            answerId: newestAnswer,
            open: onDiscussion,
            openTicket: openResultTicket,
          }
        : undefined,
    [discussionId, onDiscussion, newestAnswer, openResultTicket],
  );
  const agentChat = useDiscussionAgentChat(
    discussion,
    agentValue,
    discussionId,
    paused,
    results,
    contextSlot,
    setContextSlot,
  );
  const [answered, setAnswered] = useState<{
    id: string;
    origin: Element | null;
  } | null>(null);
  const handledAnswer = useRef<typeof answered>(null);
  const answeredRequestGone =
    answered !== null && !pending.some((item) => item.id === answered.id);
  const claimAnswerFocus = useCallback(() => {
    if (!answered || answered === handledAnswer.current) return false;
    handledAnswer.current = answered;
    const active = document.activeElement;
    return (
      active === answered.origin ||
      active === document.body ||
      Boolean(answered.origin?.closest("[data-request]")?.contains(active))
    );
  }, [answered]);
  useLayoutEffect(() => {
    // The reply and the host update can arrive in either order. When the old
    // request leaves pending, hand off to triage or let the next card take
    // focus on mount, after the old card's exit.
    if (!answeredRequestGone || (onRequestsAnswered && pending.length)) return;
    if (!claimAnswerFocus()) return;
    if (onRequestsAnswered) onRequestsAnswered();
    else messageBox.current?.focus();
  }, [
    answeredRequestGone,
    claimAnswerFocus,
    onRequestsAnswered,
    pending.length,
  ]);
  // Opened from a notification: the request waiting then takes focus, once.
  const [notifiedRequest] = useState(() =>
    focusRequest ? pending[0]?.id : undefined,
  );
  const dockTarget = useMemo(
    () =>
      requestTarget ??
      (notifiedRequest !== undefined ? { id: notifiedRequest } : null),
    [requestTarget, notifiedRequest],
  );
  const [selectedRequest, setSelectedRequest] = useState<RequestSelection>({
    selectedId: null,
    targetKey: null,
  });
  const requestSelection = useMemo<
    [RequestSelection, (next: RequestSelection) => void]
  >(() => [selectedRequest, setSelectedRequest], [selectedRequest]);
  // The message box answers a question only while that question is the card on
  // screen: an answer never reaches one the person cannot see.
  const shown =
    pending[shownRequestIndex(pending, selectedRequest, dockTarget)];
  const question =
    shown?.request === "question" && shown.free_text ? shown : undefined;
  const draft = draftOf(client, id);
  useContinuePrefill(chat, draft);
  const [editingBranch, setEditingBranch] = useState<{
    messageId: string;
    draft: ComposerDraft;
    keptAttachments: ChatAttachment[];
    attemptId: string;
    picks: { model?: string; effort?: string; permission?: string };
    error: FailureDescription | null;
    /** Settles once the draft holds the notes the message shared. */
    holdNotes: () => Promise<void>;
  } | null>(null);
  const startBranchEdit = useSteady((item: ItemOf<"user">) => {
    const branchDraft = new ComposerDraft(
      new ComposerAttachments(client.captureAttachment),
      item.text,
      [],
    );
    let loading: Promise<void> | undefined;
    const holdNotes = () =>
      (loading ??= Promise.resolve(client.sharedNotes?.(id)).then(
        (all) => {
          const shared = all?.find((each) => each.message_id === item.id);
          if (shared) branchDraft.hold(shared.notes);
        },
        (reason: unknown) => {
          loading = undefined;
          throw reason;
        },
      ));
    holdNotes().catch(() => {});
    setEditingBranch({
      messageId: item.id,
      draft: branchDraft,
      keptAttachments: [...(item.attachments ?? [])],
      attemptId: crypto.randomUUID(),
      picks: {},
      error: null,
      holdNotes,
    });
    requestAnimationFrame(() => {
      const box = messageBox.current;
      box?.focus();
      box?.setSelectionRange(box.value.length, box.value.length);
    });
  });
  const cancelBranchEdit = () => {
    setEditingBranch(null);
    requestAnimationFrame(() => {
      const box = messageBox.current;
      box?.focus();
      box?.setSelectionRange(box.value.length, box.value.length);
    });
  };
  const branchChat = useMemo<ChatState>(() => {
    if (!editingBranch || !chat.settings) return chat;
    const apply = (
      setting: NonNullable<ChatState["settings"]>["model"],
      pickedValue: string | undefined,
    ) =>
      setting && pickedValue !== undefined
        ? { ...setting, current: pickedValue, change: null }
        : setting;
    return {
      ...chat,
      settings: {
        ...chat.settings,
        model: apply(chat.settings.model, editingBranch.picks.model) ?? null,
        effort: apply(chat.settings.effort, editingBranch.picks.effort) ?? null,
        permission:
          apply(chat.settings.permission, editingBranch.picks.permission) ??
          null,
      },
    };
  }, [chat, editingBranch]);
  const questionDrafts = draft.questions;
  const answerDrafts = useSyncExternalStore(
    questionDrafts.subscribe,
    questionDrafts.snapshot,
  );
  const questionDraft = question && answerDrafts.get(question.id);
  const independentAnswer = questionDraft && !questionDraft.inComposer;
  useEffect(() => {
    if (!questionDrafts.snapshot().size) return;
    for (const item of all) {
      if (item.kind === "request" && item.state !== "pending")
        questionDrafts.close(item.id);
    }
  }, [all, questionDrafts]);
  // The Composer owns live text. The conversation only needs the draft state
  // that affects attachments, queue controls, or the route to a question.
  const draftFiles = useSyncExternalStore(
    draft.subscribe,
    () => draft.snapshot().items,
  );
  const transfer = useSyncExternalStore(
    draft.subscribe,
    () => draft.snapshot().transfer,
  );
  const queueEdits = useSyncExternalStore(
    draft.subscribe,
    () => draft.snapshot().queueEdits,
  );
  const draftLocked = useSyncExternalStore(draft.subscribe, () => {
    const { saving, transfer } = draft.snapshot();
    return saving || transfer !== null;
  });
  const hasAttachments = draftFiles.length > 0;
  const hasImages =
    hasPictureComments ||
    draftFiles.some(
      (file) =>
        file.state === "ready" &&
        file.content.dataUrl.startsWith("data:image/"),
    );
  // A message draft stays separate while the question accepts its own text.
  const answering = useSyncExternalStore(draft.subscribe, () => {
    if (!question || quotes.length || independentAnswer) return false;
    const { text, items, queueEdits, restored } = draft.snapshot();
    return !text.trim() && !items.length && !queueEdits.length && !restored;
  });
  const stoppable =
    isLive(chat) && !chat.stopping && !unconfirmedStart && chat.has_composer;
  const stopTurn = () => {
    // A refused change is about the session Stop ends, or the run it takes over.
    setAsked(null);
    return run(client.stop(id), "stop the turn").then(() => undefined);
  };
  /** Stops the turn; the Stop button leaves, so the message box takes focus. */
  const stop = () => {
    messageBox.current?.focus();
    void stopTurn().catch(() => {});
  };
  // When a menu, popover or picker last took an Esc: the next Esc a moment
  // later is the same habit (closing things), not a request to stop.
  const layerClosedAt = useRef(-Infinity);
  useEffect(() => {
    const note = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape" && document.querySelector(LAYER))
        layerClosedAt.current = performance.now();
    };
    document.addEventListener("keydown", note, true);
    return () => document.removeEventListener("keydown", note, true);
  }, []);
  /**
   * Esc stops the turn only from an empty message box or the transcript, and
   * never just after it closed a menu or popover, or from a request in the dock.
   */
  const onPaneKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (inspectorMaximized) return;
    if (
      event.key !== "Escape" ||
      event.nativeEvent.isComposing ||
      event.defaultPrevented
    )
      return;
    const target = event.target as Element;
    if (target.closest(LAYER) || document.querySelector(LAYER)) return;
    if (picked) {
      event.preventDefault();
      event.stopPropagation();
      cancelPicking();
      return;
    }
    if (editingBranch) return;
    // A beside ticket owns Escape except from the message box itself, where
    // the same empty-box shortcut can still stop the running Main Chat turn.
    if (beside && event.target !== messageBox.current) return;
    // With only sub-agents running Esc does nothing: stopping them takes Stop.
    if (!stoppable || !turnRuns(chat)) return;
    if (
      performance.now() -
        Math.max(layerClosedAt.current, searchClosedAt.current) <
      ESC_AFTER_LAYER_MS
    )
      return;
    if (target.closest(".chat-activity")) return;
    if ((messageBox.current?.value ?? "").trim() !== "" || hasAttachments)
      return;
    event.preventDefault();
    stop();
  };
  /** Deny was answered: the box invites what to do instead, until the next send. */
  const [denied, setDenied] = useState(false);
  // The turn the Deny was in has ended: the next one starts from a plain box.
  if (denied && !isLive(chat)) setDenied(false);
  const deniedChoice = (requestId: string, response: RequestAnswer) => {
    if (!("option_id" in response)) return false;
    const request = pending.find((item) => item.id === requestId);
    return (
      request?.request === "approval" &&
      request.options.some(
        (option) => option.id === response.option_id && isDenyOption(option),
      )
    );
  };
  const answer = (requestId: string, response: RequestAnswer) =>
    client.answer(id, requestId, response).then(
      () => {
        setFailure(null);
        if (deniedChoice(requestId, response)) setDenied(true);
      },
      (reason: unknown) => {
        // The host no longer holds the request, even if the dock still shows it.
        if (reason instanceof ChatError && reason.code === "stale")
          setFailure({ failure: REQUEST_CLOSED });
        else throw reason;
        if (onRequestsAnswered) throw reason;
        return false as const;
      },
    );
  const finishEdit = (result: boolean | undefined) => {
    if (result === false)
      throw new ChatError(
        "stale",
        "The message is no longer available to edit.",
      );
  };
  const focusEdit = () => {
    // Edit and Retry own focus only when invoked. Confirmation may finish after
    // the person moves elsewhere, even in a different mount of the composer.
    const box = messageBox.current;
    box?.focus();
    box?.setSelectionRange(box.value.length, box.value.length);
  };
  const applyQueueReceipts = (status: QueueEditStatus, key?: string) => {
    const { sameDraft, acknowledgedQuotes } = draft.settleQueueEdits(
      status,
      key,
    );
    if (acknowledgedQuotes.length) clearQuotes(id, acknowledgedQuotes);
    return sameDraft;
  };
  const edit = (queuedId: string) => {
    if (draft.snapshot().transfer) return;
    focusEdit();
    const transferId = crypto.randomUUID();
    let notice: string | undefined;
    void run(
      draft.editQueued(
        queuedId,
        async () => {
          const { saves, removals } = draft.queueEditsToCheck();
          if (saves.length || removals.length) {
            const status = await client.checkQueueEdits(id, saves, removals);
            if (!draft.belongsToWorkspace()) return;
            const current = draft.snapshot();
            const currentQuotes = quoteDraft(id);
            const sameDraft = applyQueueReceipts(
              status,
              queueRequestKey(
                quotedMessage(currentQuotes, current.text.trim()),
                [...linksOf(current.tokens), ...quoteLinks(currentQuotes)],
                current,
                current.queueEdits,
                currentQuotes.flatMap((quote) =>
                  quote.picture ? [quote.picture] : [],
                ),
              ),
            );
            if (status.saved.length && !sameDraft) {
              notice = previousSave;
              return;
            }
            if (draft.queueEditsToCheck().saves.length) {
              notice =
                "Send the previous edit before editing another queued message.";
              return;
            }
          }
          const original = addressed.get(queuedId);
          const others = draft.snapshot();
          if (
            others.queueEdits.length &&
            others.recipient?.id !== original?.id
          ) {
            notice =
              "Send the previous edit before editing a message for someone else.";
            return;
          }
          const payload = await client.editQueued(id, queuedId);
          const excluded = chatAgents?.skipped?.find(
            (skip) => skip.message_id === queuedId,
          )?.excluded;
          const choice = chatAgents?.choices.find(
            (agent) => agent.id === original?.id,
          );
          return (
            payload && {
              ...payload,
              excluded,
              held: (await client.sharedNotes?.(id))?.find(
                (shared) => shared.message_id === queuedId,
              )?.notes,
              // A removed Agent stays named, so the edit cannot go elsewhere.
              recipient: original
                ? (choice ?? { ...original, handle: "" })
                : null,
            }
          );
        },
        () => client.confirmQueueEdit(id, queuedId, transferId),
      ),
      "edit the queued message",
    )
      .then(() => {
        if (notice && draft.belongsToWorkspace()) setArrival(notice);
      })
      .catch(() => {});
  };
  // Hold the opening page until the saved cursor comes into view through history paging.
  const [unread, setUnread] = useState<{
    arrival?: ReturnType<typeof transcriptArrival>;
    opening?: { items: TranscriptItem[]; cursor: string };
  }>(() => {
    const cursor = chat.read_through;
    return cursor && snapshot.earlier && transcriptReadIndex(items, cursor) < 0
      ? { opening: { items, cursor } }
      : { arrival: transcriptArrival(items, chat) };
  });
  const opening = unread.opening;
  if (opening && items[0]?.id !== opening.items[0]?.id) {
    const prefixEnd = items.findIndex(
      (item) => item.id === opening.items[0]?.id,
    );
    const seen = transcriptReadIndex(items, opening.cursor);
    if (seen >= 0 && prefixEnd > seen) {
      setUnread({
        arrival: transcriptArrival(
          [...items.slice(0, prefixEnd), ...opening.items],
          { read_through: opening.cursor, unseen: false },
        ),
      });
    } else if (!snapshot.earlier) setUnread({});
  }
  const requestedBefore = useRef(Infinity);
  const historyStart = snapshot.history_start;
  const restoring =
    opening !== undefined && snapshot.earlier && historyStart != null;
  useEffect(() => {
    if (
      !visible ||
      !restoring ||
      !history ||
      history.loading ||
      history.error ||
      historyStart == null ||
      historyStart >= requestedBefore.current
    )
      return;
    requestedBefore.current = historyStart;
    loadEarlier();
  }, [history, historyStart, loadEarlier, restoring, visible]);
  // The host keeps the furthest item read; while the person scrolls, one write
  // per pause is enough, and leaving the Chat sends what is still waiting.
  const readThrough = useRef<{ item?: string | undefined; timer?: number }>({});
  useEffect(() => {
    const pending = readThrough.current;
    return () => {
      window.clearTimeout(pending.timer);
      if (pending.item && draft.belongsToWorkspace())
        void client.readThrough(id, pending.item).catch(() => {});
      pending.item = undefined;
    };
  }, [client, draft, id]);
  const { root, content, marker, following, reading, follow, onScroll } =
    useTranscriptScroll(id, {
      historyStart: snapshot.history_start ?? null,
      openingReady: !restoring,
      onRead(itemId) {
        const pending = readThrough.current;
        pending.item = itemId;
        window.clearTimeout(pending.timer);
        pending.timer = window.setTimeout(() => {
          pending.item = undefined;
          if (draft.belongsToWorkspace())
            void client.readThrough(id, itemId).catch(() => {});
        }, READ_THROUGH_MS);
      },
    });
  const showMessage = (messageId: string) => {
    if (!root.current) return false;
    const escaped =
      typeof CSS !== "undefined" && typeof CSS.escape === "function"
        ? CSS.escape(messageId)
        : messageId.replace(/["\\]/g, "\\$&");
    const target = root.current.querySelector<HTMLElement>(
      `[data-chat-search="${escaped}"]`,
    );
    if (!target) return false;
    target.tabIndex = -1;
    target.focus({ preventScroll: true });
    if (reading.jump) reading.jump(target);
    else target.scrollIntoView?.({ block: "center" });
    return true;
  };
  const jumpToMessage = useEffectEvent(showMessage);
  const jumpedMessage = useRef(0);
  useEffect(() => {
    if (!messageTarget || jumpedMessage.current === messageTarget.n) return;
    if (jumpToMessage(messageTarget.id))
      jumpedMessage.current = messageTarget.n;
  }, [messageTarget]);
  const readingPane = useRef<HTMLDivElement>(null);
  const narrowOutline = useNarrowPane(readingPane, 580);
  const itemsRoot = textDeltaRoot(items);
  const partsRoot = partsDeltaRoot(parts);
  const rawOutline = useMemo(
    () =>
      picked || narrowOutline
        ? EMPTY_OUTLINE
        : turnOutline(partsRoot, itemsRoot, chat.sub_agents),
    [chat.sub_agents, itemsRoot, narrowOutline, partsRoot, picked],
  );
  const [stableOutline, setStableOutline] =
    useState<OutlineTurn[]>(EMPTY_OUTLINE);
  const outline = sameOutline(stableOutline, rawOutline)
    ? stableOutline
    : rawOutline;
  if (outline !== stableOutline) {
    setStableOutline(outline);
  }
  const outlineIds = useMemo(
    () => new Map(outline.map((turn) => [turn.anchor, turn.id])),
    [outline],
  );
  const [currentOutlineTurn, setCurrentOutlineTurn] = useState<string>();
  const outlineAnchor = (id: string) =>
    Array.from(
      root.current?.querySelectorAll<HTMLElement>("[data-chat-jump]") ?? [],
    ).find((anchor) => anchor.dataset.chatJump === id);
  const onOutlineTurn = useSteady((turn: OutlineTurn) => {
    const anchor = outlineAnchor(turn.anchor);
    if (!anchor) return;
    anchor.tabIndex = -1;
    anchor.focus({ preventScroll: true });
    reading.jump?.(anchor);
    setCurrentOutlineTurn(turn.id);
  });
  const onOutlineAgent = useSteady((agent: OutlineAgent) =>
    showSubAgent(agent.id, agent.anchor),
  );
  const followOutlineFrame = useRef<number | null>(null);
  const followOutline = useSteady(() => {
    if (narrowOutline || outline.length < 2 || !root.current) return;
    const box = root.current;
    if (
      reading.follows() &&
      box.scrollHeight - box.scrollTop - box.clientHeight <= 8
    ) {
      setCurrentOutlineTurn(outline.at(-1)?.id);
      return;
    }
    const line = box.getBoundingClientRect().top + box.clientHeight / 4;
    const anchors = box.querySelectorAll<HTMLElement>("[data-chat-jump]");
    let lo = 0;
    let hi = anchors.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (anchors[mid]!.getBoundingClientRect().top <= line) lo = mid + 1;
      else hi = mid;
    }
    let current = outline[0]?.id;
    for (let index = lo - 1; index >= 0; index -= 1) {
      const jump = anchors[index]!.dataset.chatJump;
      const id = jump ? outlineIds.get(jump) : undefined;
      if (id) {
        current = id;
        break;
      }
    }
    setCurrentOutlineTurn(current);
  });
  const scheduleFollowOutline = () => {
    if (narrowOutline || outline.length < 2) return;
    if (followOutlineFrame.current !== null) return;
    followOutlineFrame.current = window.requestAnimationFrame(() => {
      followOutlineFrame.current = null;
      followOutline();
    });
  };
  useEffect(
    () => () => {
      if (followOutlineFrame.current !== null) {
        window.cancelAnimationFrame(followOutlineFrame.current);
        followOutlineFrame.current = null;
      }
    },
    [],
  );
  /** Sending resumes following. */
  const sent = <T,>(action: Promise<T>) => {
    setDenied(false);
    follow();
    setAsked(null);
    return action;
  };
  // Sends already on their way, so a second press sends nothing more.
  const sendingQueued = useRef(new Map<string, Promise<void>>());
  const sendQueued = (queuedId: string) => {
    let sending = sendingQueued.current.get(queuedId);
    if (!sending) {
      sending = run(
        client.sendQueuedNow(id, queuedId),
        "send the queued message",
      )
        .then(() => {})
        .finally(() => sendingQueued.current.delete(queuedId));
      sendingQueued.current.set(queuedId, sending);
    }
    return sending;
  };
  useLayoutEffect(() => {
    messageAgain.current = {
      send: (queuedId) => void sent(sendQueued(queuedId)).catch(() => {}),
      edit,
    };
  });
  const submitMessage = async (
    action: "send" | "queue",
    text: string,
    links: LinkRef[],
    attachments?: ChatAttachmentInput[],
    recipient?: string,
    excluded?: string[],
  ) => {
    if (recoverAccount) return "keep_draft" as const;
    const outgoingText = quotedMessage(quotes, text);
    const outgoingLinks = [...links, ...quoteLinks(quotes)];
    const submitted = draft.snapshot();
    const pictureAnchors = quotes.flatMap((quote) =>
      quote.picture ? [quote.picture] : [],
    );
    const requestKey = (messageIds: string[]) =>
      queueRequestKey(
        outgoingText,
        outgoingLinks,
        submitted,
        messageIds,
        pictureAnchors,
      );
    let queueEdit: QueueEditSave | undefined;
    let attemptedDraft = submitted;
    let notice: string | undefined;
    const send = async (): Promise<SaveResult> => {
      notice = undefined;
      const { saves, removals } = draft.queueEditsToCheck();
      if (saves.length || removals.length) {
        const status = await client.checkQueueEdits(id, saves, removals);
        if (!draft.belongsToWorkspace()) return "keep_draft";
        const sameDraft = applyQueueReceipts(
          status,
          requestKey(queueEdit?.messageIds ?? submitted.queueEdits),
        );
        if (status.saved.length) {
          if (!sameDraft) notice = previousSave;
          return sameDraft ? undefined : "keep_draft";
        }
      }
      const messageIds = draft.snapshot().queueEdits;
      if (
        queueEdit?.messageIds.some((queuedId) => !messageIds.includes(queuedId))
      ) {
        notice =
          "A queued message from the earlier edit is gone. Your draft is ready to send.";
        return "keep_draft";
      }
      const {
        attachments: outgoingAttachments,
        verifiedRecipient,
        commentGuard,
      } = hasCommentDraft
        ? await prepareCommentSend(
            client,
            id,
            quotes,
            action,
            recipient,
            attachments,
          )
        : {
            attachments,
            verifiedRecipient: recipient,
            commentGuard: undefined,
          };
      if (!draft.belongsToWorkspace()) return "keep_draft";
      requireCurrentCommentDraft(
        id,
        quotes,
        draft.snapshot().recipient?.id === submitted.recipient?.id,
      );
      if (!queueEdit && messageIds.length) {
        attemptedDraft = draft.snapshot();
        const key = requestKey(messageIds);
        queueEdit = { commandId: draft.requestId(key), messageIds };
        draft.rememberQueueSave(queueEdit, key, attemptedDraft, quotes);
      }
      if (commentGuard) {
        await client[action](
          id,
          outgoingText,
          outgoingLinks,
          outgoingAttachments,
          queueEdit,
          verifiedRecipient,
          excluded,
          submitted.notes,
          commentGuard,
        );
      } else if (submitted.notes.length) {
        await client[action](
          id,
          outgoingText,
          outgoingLinks,
          outgoingAttachments,
          queueEdit,
          verifiedRecipient,
          excluded,
          submitted.notes,
        );
      } else if (excluded) {
        await client[action](
          id,
          outgoingText,
          outgoingLinks,
          outgoingAttachments,
          queueEdit,
          verifiedRecipient,
          excluded,
        );
      } else if (verifiedRecipient) {
        await client[action](
          id,
          outgoingText,
          outgoingLinks,
          outgoingAttachments,
          queueEdit,
          verifiedRecipient,
        );
      } else if (queueEdit) {
        await client[action](
          id,
          outgoingText,
          outgoingLinks,
          outgoingAttachments,
          queueEdit,
        );
      } else if (outgoingAttachments) {
        await client[action](
          id,
          outgoingText,
          outgoingLinks,
          outgoingAttachments,
        );
      } else {
        await client[action](id, outgoingText, outgoingLinks);
      }
      if (queueEdit && draft.belongsToWorkspace())
        applyQueueReceipts({ saved: [queueEdit.commandId], removed: [] });
      if (draft.belongsToWorkspace()) clearQuotes(id, quotes);
    };
    const save = (): Promise<SaveResult> =>
      run(
        sent(send()),
        action === "send" ? "send the message" : "queue the message",
        () => {
          messageBox.current?.focus();
          if (queueEdit)
            draft.save(action, save, draft.changedSince(attemptedDraft));
          else retrySend.current?.();
        },
        action === "send" && submitted.queueEdits.length === 0,
      ).then((result) => {
        if (notice && draft.belongsToWorkspace()) setArrival(notice);
        return result;
      });
    return save();
  };
  /** An Agent on another Chat app answers in a new Chat that continues this one. */
  const continueInNewChat = async (
    agentId: string,
    text: string,
    links: LinkRef[],
    attachments: ChatAttachmentInput[] = [],
    excluded: string[] = [],
  ): Promise<SaveResult> => {
    const submitted = draft.snapshot();
    const input = {
      chat_id: id,
      agent_id: agentId,
      message: quotedMessage(quotes, text),
      links: [...links, ...quoteLinks(quotes)],
      attachments,
      excluded,
      notes: submitted.notes,
    };
    // A retry of the same message finds the same new Chat.
    const command_id = draft.requestId(
      JSON.stringify([
        "continue",
        {
          ...input,
          attachments: submitted.items.map((item) => item.id),
          pictures: quotes.flatMap((quote) =>
            quote.picture ? [quote.picture] : [],
          ),
        },
      ]),
    );
    const created = await run(
      (async () => {
        if (!client.continueChat)
          throw new ChatError("failed", "This Chat can’t be continued here.");
        const outgoing = hasCommentDraft
          ? await prepareCommentSend(
              client,
              id,
              quotes,
              "continue",
              agentId,
              attachments,
            )
          : { attachments, commentGuard: undefined };
        if (hasCommentDraft) {
          if (!draft.belongsToWorkspace()) return;
          requireCurrentCommentDraft(
            id,
            quotes,
            draft.snapshot().recipient?.id === submitted.recipient?.id,
          );
        }
        const continued = {
          command_id,
          ...input,
          attachments: outgoing.attachments ?? [],
        };
        const outcome = outgoing.commentGuard
          ? await client.continueChat(continued, outgoing.commentGuard)
          : await client.continueChat(continued);
        if (hasCommentDraft && outcome.send_error)
          throw new LineCommentSendError(
            "The new Chat opened without accepting the message. Your comments are still in this draft.",
          );
        return outcome;
      })(),
      "start the new Chat",
      () => retrySend.current?.(),
    );
    if (!created || !draft.belongsToWorkspace()) return "keep_draft";
    // The Chat exists but holds no message: the words wait in its composer.
    if (created.send_error) {
      const recovered = draftOf(client, created.chat_id);
      await recovered.recover({
        text: input.message,
        attachments,
        excluded,
      });
      recovered.addNotes(input.notes);
      arrivals.set(
        created.chat_id,
        `Your message wasn’t sent. ${sentence(created.send_error)} It’s in the box below.`,
      );
    }
    clearQuotes(id, quotes);
    requestChat({
      kind: "open",
      chatId: created.chat_id,
      retention: "active",
    });
    return "continued";
  };
  const sendFromComposer = async (
    text: string,
    linksToSend: LinkRef[],
    attachmentsToSend?: ChatAttachmentInput[],
    recipient?: string,
    excluded?: string[],
  ) => {
    if (recoverAccount) return "keep_draft" as const;
    if (chatAgents?.elsewhere?.some((agent) => agent.id === recipient))
      return continueInNewChat(
        recipient ?? "",
        text,
        linksToSend,
        attachmentsToSend,
        excluded,
      );
    if (!answering || !question || attachmentsToSend?.length)
      return submitMessage(
        "send",
        text,
        linksToSend,
        attachmentsToSend,
        recipient,
        excluded,
      );
    const response = { text };
    if (!questionDrafts.begin(question.id, response, true))
      return "keep_draft" as const;
    try {
      await run(
        sent(client.answer(id, question.id, response)),
        "send your answer",
      );
      questionDrafts.settle(question.id, response, true);
    } catch (reason) {
      questionDrafts.settle(question.id, response, false);
      throw reason;
    }
  };
  const queueFromComposer = (
    text: string,
    linksToSend: LinkRef[],
    attachmentsToSend?: ChatAttachmentInput[],
    recipient?: string,
    excluded?: string[],
  ) =>
    submitMessage(
      "queue",
      text,
      linksToSend,
      attachmentsToSend,
      recipient,
      excluded,
    );
  const canStopFromComposer =
    isLive(chat) || chat.can_retry_stop || liveTasks(chat).length > 0;
  const changeSetting = (
    setting: "model" | "effort" | "permission",
    value: string,
  ) =>
    run(client.changeSetting(id, setting, value), "change the setting").then(
      (outcome) => {
        setAsked({
          setting,
          outcome,
          label: labelOf(chat.settings?.[setting], value),
        });
      },
    );
  const sendBranchFromComposer = async (
    text: string,
    linksToSend: LinkRef[],
    attachmentsToSend?: ChatAttachmentInput[],
  ): Promise<SaveResult> => {
    if (!editingBranch || !client.branchFromMessage) return "keep_draft";
    const activeBranch = editingBranch;
    const fail = (error: FailureDescription | null) =>
      setEditingBranch((current) =>
        current && current.attemptId === activeBranch.attemptId
          ? { ...current, error }
          : current,
      );
    fail(null);
    try {
      await activeBranch.holdNotes();
    } catch (reason) {
      fail({
        ...describeFailure(reason, "load the message’s notes"),
        sentence:
          "The notes this message shared couldn’t be loaded. Try again.",
      });
      return "keep_draft";
    }
    const { notes } = activeBranch.draft.snapshot();
    try {
      const created = await client.branchFromMessage({
        command_id: activeBranch.attemptId,
        source_chat_id: id,
        message_id: activeBranch.messageId,
        message: text,
        ...(notes.length > 0 && { notes }),
        ...(linksToSend.length > 0 && { links: linksToSend }),
        ...(activeBranch.keptAttachments.length > 0 && {
          source_attachment_ids: activeBranch.keptAttachments.map(
            (file) => file.id,
          ),
        }),
        ...(attachmentsToSend &&
          attachmentsToSend.length > 0 && { attachments: attachmentsToSend }),
        ...(activeBranch.picks.model !== undefined && {
          model: activeBranch.picks.model,
        }),
        ...(activeBranch.picks.effort !== undefined && {
          effort: activeBranch.picks.effort,
        }),
        ...(activeBranch.picks.permission !== undefined && {
          permission: activeBranch.picks.permission,
        }),
      });
      if (!draft.belongsToWorkspace()) return "keep_draft";
      if (created.send_error) {
        const failure = describeFailure(
          new ChatError("failed", created.send_error),
          "send the first message",
          { readable: true },
        );
        const keptNote =
          activeBranch.keptAttachments.length > 0
            ? " Re-attach kept files if needed."
            : "";
        const sentenceText = failure.sentence
          ? `${failure.sentence} Your message is in the box below.${keptNote}`
          : `Your message wasn’t sent, so it’s in the box below.${keptNote}`;
        const recovered = draftOf(client, created.chat_id);
        await recovered.recover({
          text,
          attachments: attachmentsToSend ?? [],
        });
        recovered.addNotes(notes);
        if (!draft.belongsToWorkspace()) return "keep_draft";
        arrivalFailures.set(created.chat_id, {
          ...failure,
          title: "Couldn’t send the first message",
          sentence: sentenceText,
        });
      }
      setEditingBranch(null);
      (onBranched ?? onOpenChat)?.(created.chat_id);
      return;
    } catch (reason: unknown) {
      if (!draft.belongsToWorkspace()) return "keep_draft";
      const failure = describeFailure(reason, "start a new Chat", {
        readable: true,
      });
      const sentenceText =
        failure.sentence || "The message wasn’t sent. Try again.";
      fail({ ...failure, sentence: sentenceText });
      return "keep_draft";
    }
  };
  const changeSettingFromComposer = (
    setting: "model" | "effort" | "permission",
    value: string,
  ) => {
    if (editingBranch) {
      setEditingBranch((current) =>
        current
          ? { ...current, picks: { ...current.picks, [setting]: value } }
          : current,
      );
      return;
    }
    void changeSetting(setting, value).catch(() => {});
  };
  useLayoutEffect(
    () => () => {
      composerBridge?.set(null, null);
    },
    [composerBridge],
  );
  const messageCount = useMemo(
    () => itemsRoot.filter(isMessage).length,
    [itemsRoot],
  );
  const pickableMessageCount = picked
    ? items.filter(canPickHistoryMessage).length
    : 0;
  // Pickers and menus opened in the conversation stay below the pane header.
  const [body, setBody] = useState<HTMLDivElement | null>(null);
  const trashed = chat.retention === "trashed";
  const onNotice = (action: Exclude<ButtonAction, "copy-command">) => {
    if (action === "check") quietly(client.checkAgain(id), "check again");
    else if (action === "continue" && problem?.resets_at != null)
      quietly(
        client.scheduleContinue(
          id,
          new Date(problem.resets_at * 1000).toISOString(),
        ),
        "schedule continuation",
      );
    else if (action === "stop") stop();
    else if (action === "start-fresh") {
      void run(client.resume(id, { kind: "none" }), "start a fresh session")
        .then(() => setFreshStarts((count) => count + 1))
        .catch(() => {});
    } else if (action === "resume") setResuming(true);
    else if (chat.problem?.message_id)
      quietly(
        client.resolveUncertain(
          id,
          chat.problem.message_id,
          action === "resend" ? "resend" : "discard",
        ),
        action === "resend" ? "send it again" : "discard it",
      );
  };
  const folderPicker = (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button size="sm">
          Choose a folder… <ChevronDown aria-hidden />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-72">
        <ChatFolderChoices
          unavailableFolder={chat.folder.path}
          onPick={(path) =>
            quietly(client.setFolder(id, path), "change the folder")
          }
          onBrowseError={(reason) =>
            setFailure(chatFailure(reason, "change the folder"))
          }
        />
      </DropdownMenuContent>
    </DropdownMenu>
  );
  const continued = chat.continued_from;
  const steadyOpenContinued = useSteady(
    (
      chatId: string,
      messageId?: string,
      retention?: "active" | "archived" | "trashed",
    ) => onOpenChat?.(chatId, messageId, retention),
  );
  const transcriptLead = useMemo(
    () =>
      sourcePlace || historyControl || continued ? (
        <>
          {sourcePlace && <AgentSourceComments place={sourcePlace} />}
          {historyControl}
          {continued &&
            (continued.available ? (
              <button
                type="button"
                className="chat-continued-from"
                onClick={() =>
                  steadyOpenContinued(
                    continued.chat_id,
                    continued.message_id,
                    continued.retention,
                  )
                }
              >
                Continues from {continued.title}
              </button>
            ) : (
              <p className="chat-continued-from chat-fine">
                Continues from {continued.title}
              </p>
            ))}
        </>
      ) : undefined,
    [sourcePlace, historyControl, continued, steadyOpenContinued],
  );
  const followedBy = chatAgents?.followed_by;
  const agentTrail = agentParts.trail;
  const issueCard = issue.card;
  const transcriptTrail = useMemo(
    () =>
      followedBy?.length ? (
        <>
          {agentTrail}
          {issueCard}
          <div className="agent-followed">
            {followedBy.map((next) => (
              <ContinuedLink key={next.chat_id} chat={next} />
            ))}
          </div>
        </>
      ) : discussion ? (
        <>
          {agentTrail}
          {issueCard}
        </>
      ) : (
        agentTrail
      ),
    [followedBy, agentTrail, issueCard, discussion],
  );
  const steadyPickMessage = useSteady((itemId: string, include: boolean) => {
    if (pickInFlight.current) return;
    setPicked((current) => {
      if (!current) return current;
      const next = new Set(current);
      if (include) next.add(itemId);
      else next.delete(itemId);
      return next;
    });
  });
  const steadyJumpToLatest = useSteady((fromKeyboard: boolean) => {
    follow();
    if (fromKeyboard) messageBox.current?.focus();
  });
  const openDockAsker = useSteady((agent: SubAgent, opener: string) =>
    showSubAgent(agent.id, opener),
  );
  const steadyAnswer = useSteady(answer);
  const onDockAnswered = useSteady(
    (requestId: string, origin: Element | null) =>
      setAnswered({ id: requestId, origin }),
  );
  const onDockLeave = useSteady(() => messageBox.current?.focus());
  const restartNotice = chat.restart_notice;
  const dockLead = useMemo(
    () =>
      restartNotice ? (
        <RestartNotice notice={restartNotice} harness={harness} />
      ) : undefined,
    [restartNotice, harness],
  );
  const chatSubAgents = chat.sub_agents;
  const dockAsker = useMemo(
    () =>
      chatSubAgents.length > 0
        ? { agents: chatSubAgents, open: openDockAsker }
        : undefined,
    [chatSubAgents, openDockAsker],
  );
  const isEditingBranch = Boolean(editingBranch);
  const branchHasKeptAttachments = Boolean(
    editingBranch && editingBranch.keptAttachments.length > 0,
  );
  const questionPending = Boolean(questionDraft?.pending);
  const hasLastInput = Boolean(lastInput);
  const answeringForComposer = !isEditingBranch && answering;
  const deniedWithoutPending =
    !isEditingBranch && denied && pending.length === 0;
  const composerPlaceholderFor = useCallback(
    (name: string) => {
      const words = composerPlaceholder(
        chat,
        answeringForComposer,
        deniedWithoutPending,
        hasImages,
        name,
      );
      const plain =
        words === `Message ${name}` || words === `Queue for ${name}`;
      if (!plain) return words;
      // An Agent's Home is one running Chat, not replies.
      if (homeAgent) return `Message ${name}…`;
      if (discussion && chat.activity === "failed") return `Write to ${name}…`;
      return hasLastInput ? `Reply to ${name}…` : `Message ${name}…`;
    },
    [
      chat,
      answeringForComposer,
      deniedWithoutPending,
      hasImages,
      homeAgent,
      discussion,
      hasLastInput,
    ],
  );
  const composerControlsFn = useCallback(
    (text: string, hasAtt: boolean) => {
      if (isEditingBranch)
        return {
          send: "send" as const,
          label: "Send in new Chat",
          enabled: text.trim().length > 0 || hasAtt || branchHasKeptAttachments,
        };
      const controls = composerControls(
        chat,
        text,
        answering,
        hasAtt,
        hasImages,
      );
      if (recoverAccount)
        return {
          ...controls,
          enabled: false,
          queues: false,
          steers: false,
        };
      return answering && questionPending
        ? { ...controls, enabled: false }
        : controls;
    },
    [
      isEditingBranch,
      branchHasKeptAttachments,
      chat,
      answering,
      hasImages,
      recoverAccount,
      questionPending,
    ],
  );
  const steadySendQueued = useSteady(sendQueued);
  const steadyReorderQueued = useSteady((expected: string[], order: string[]) =>
    run(
      client.reorderQueued(id, expected, order),
      "reorder the queued messages",
    ),
  );
  const steadyEditQueued = useSteady(edit);
  const steadyRemoveQueued = useSteady((queuedId: string) => {
    const remove = () => {
      if (draft.locked()) return;
      draft.rememberQueueRemoval(queuedId);
      const origin = document.activeElement;
      void run(
        client.removeQueued(id, queuedId),
        "remove the queued message",
        remove,
      )
        .then(() => {
          if (!draft.belongsToWorkspace()) return;
          draft.settleQueueEdits({
            saved: [],
            removed: [queuedId],
          });
          // Undo queues the text again, at the end. A message with
          // files cannot be rebuilt from what the queue shows.
          const removed = chat?.queue.find((each) => each.id === queuedId);
          if (removed?.text && !removed.attachments?.length)
            statusLine.show({
              message: "Removed the message from the queue",
              undo: () => queueAgain(client, id, removed.id, removed.text),
            });
          if (
            document.activeElement === origin ||
            document.activeElement === document.body
          )
            messageBox.current?.focus();
        })
        .catch(() => {});
    };
    remove();
  });
  const steadyResumeQueue = useSteady(() =>
    quietly(client.resumeQueue(id), "resume the queue"),
  );
  const composerQueue = useMemo(
    () =>
      isEditingBranch ? undefined : (
        <MemoChatQueueSection
          chat={chat}
          onSendNow={steadySendQueued}
          onReorder={steadyReorderQueued}
          queueEdits={queueEdits}
          draftLocked={draftLocked}
          onEdit={steadyEditQueued}
          onRemove={steadyRemoveQueued}
          onResume={steadyResumeQueue}
        />
      ),
    [
      isEditingBranch,
      chat,
      steadySendQueued,
      steadyReorderQueued,
      queueEdits,
      draftLocked,
      steadyEditQueued,
      steadyRemoveQueued,
      steadyResumeQueue,
    ],
  );
  // The box a person is in: the small one over a maximized inspector, if shown.
  const typingBox = useMemo(
    () => ({
      get current() {
        return composerBridge?.store.inputRef.current ?? messageBox.current;
      },
    }),
    [composerBridge],
  );
  const handoff = useChatHandover({
    chat,
    draft,
    agents: chatAgents?.choices,
    addresses: addressed,
    turnRecipient,
    messageBox: typingBox,
    editing: Boolean(editingBranch),
    run,
    quietly,
    onEditQueued: steadyEditQueued,
    onRemoveQueued: steadyRemoveQueued,
    onShow: (source) => {
      if ("message" in source) showMessage(source.message);
      else {
        const turn = all.find(
          (item) => item.kind === "turn" && item.turn_id === source.turn,
        );
        if (turn) showMessage(turn.id);
      }
    },
    onFolderFailure: (reason) =>
      setFailure(chatFailure(reason, "change the folder")),
  });
  const handingOff = handoff.picking || handoff.held;
  const composerPaused = paused && !(pausedForAdvice && handingOff);
  // Let styles read the composer mode without matching :has() across the
  // transcript whenever the textarea changes.
  const showComposer =
    !picked && !trashed && chat.has_composer && !composerPaused;
  const pausedCard = useRef<HTMLDivElement>(null);
  const wasPickingFromPause = useRef(false);
  useEffect(() => {
    if (wasPickingFromPause.current && !handingOff) pausedCard.current?.focus();
    wasPickingFromPause.current = pausedForAdvice && handoff.picking;
  }, [handingOff, handoff.picking, pausedForAdvice]);
  const heldForMenu = handoff.held || Boolean(editingBranch) || trashed;
  const handoverChat = useMemo(
    () => ({ chatId: id, held: heldForMenu }),
    [id, heldForMenu],
  );
  /** Sending is the handoff: the words leave with it, or stay with why. */
  const sendHandoff = (
    send: NonNullable<typeof handoff.send>,
    text: string,
    linksToSend: LinkRef[],
    attachmentsToSend?: ChatAttachmentInput[],
  ) => {
    if (hasCommentDraft)
      return run(
        Promise.reject(
          new LineCommentSendError(
            "To send these review comments, cancel the handoff and send them in this Chat. To hand off now, remove the comments from your draft.",
          ),
        ),
        "send the message",
      );
    return run(
      sent(
        send(
          quotedMessage(quotes, text),
          [...linksToSend, ...quoteLinks(quotes)],
          attachmentsToSend,
        ).then((result) => {
          if (result !== "keep_draft" && draft.belongsToWorkspace())
            clearQuotes(id, quotes);
          return result;
        }),
      ),
      "send the message",
      () => retrySend.current?.(),
    );
  };
  const steadyCancelBranchEdit = useSteady(cancelBranchEdit);
  const steadyAdoptTransfer = useSteady(() =>
    quietly(
      draft.adoptTransfer()?.then(finishEdit) ?? Promise.resolve(),
      "edit the queued message",
    ),
  );
  const steadyRetryTransfer = useSteady(() => {
    focusEdit();
    quietly(
      draft.retryTransfer()?.then(finishEdit) ?? Promise.resolve(),
      "edit the queued message",
    );
  });
  const composerAbove = useMemo(
    () =>
      editingBranch ? (
        <>
          <div className="chat-branch-banner" role="status">
            <span className="chat-branch-banner-lead">
              <Pencil size={14} className="shrink-0" aria-hidden />
              <span>
                Sending starts a new Chat from here. This Chat and your files
                stay as they are.
              </span>
            </span>
            <IconButton
              type="button"
              variant="ghost"
              size="icon-compact"
              label="Cancel editing"
              onClick={steadyCancelBranchEdit}
            >
              <X aria-hidden />
            </IconButton>
          </div>
          {editingBranch.keptAttachments.length > 0 && (
            <ul
              className="chat-branch-attachments"
              aria-label="Kept attachments"
            >
              {editingBranch.keptAttachments.map((file) => (
                <li key={file.id} className="chat-branch-file">
                  <span>{file.name}</span>
                  <IconButton
                    type="button"
                    variant="ghost"
                    size="icon-compact"
                    label={`Remove ${file.name}`}
                    onClick={() =>
                      setEditingBranch((current) =>
                        current
                          ? {
                              ...current,
                              keptAttachments: current.keptAttachments.filter(
                                (item) => item.id !== file.id,
                              ),
                            }
                          : current,
                      )
                    }
                  >
                    <X aria-hidden />
                  </IconButton>
                </li>
              ))}
            </ul>
          )}
        </>
      ) : (
        <>
          {transfer === "adopting" && (
            <AdoptQueueEdit adopt={steadyAdoptTransfer} />
          )}
          {transfer === "unconfirmed" && (
            <div className="flex items-center gap-2 px-3 py-2" role="status">
              Couldn’t confirm the queued message moved into the draft.
              <Button
                type="button"
                variant="outline"
                size="compact"
                onClick={steadyRetryTransfer}
              >
                Retry queue edit
              </Button>
            </div>
          )}
          <NewDesignHoldForTab chatId={id} />
          <ComposerQuotes
            quotes={quotes}
            chatId={id}
            onRemove={removeQuote}
            onEditComment={editComment}
            onRemovePicture={removePicture}
          />
        </>
      ),
    [
      editingBranch,
      setEditingBranch,
      steadyCancelBranchEdit,
      transfer,
      steadyAdoptTransfer,
      steadyRetryTransfer,
      quotes,
      removeQuote,
      editComment,
      removePicture,
      id,
    ],
  );
  const steadyComposerSend = useSteady(
    (
      text: string,
      linksToSend: LinkRef[],
      attachmentsToSend?: ChatAttachmentInput[],
      recipient?: string,
      excluded?: string[],
    ) =>
      editingBranch
        ? sendBranchFromComposer(text, linksToSend, attachmentsToSend)
        : handoff.send
          ? sendHandoff(handoff.send, text, linksToSend, attachmentsToSend)
          : sendFromComposer(
              text,
              linksToSend,
              attachmentsToSend,
              recipient,
              excluded,
            ),
  );
  const steadyComposerQueue = useSteady(
    (...message: Parameters<typeof queueFromComposer>) =>
      handoff.send
        ? sendHandoff(handoff.send, message[0], message[1], message[2])
        : queueFromComposer(...message),
  );
  const answeringQuestion =
    answering && !handoff.picking ? question?.id : undefined;
  const inlineQuestion = answeringForComposer ? answeringQuestion : undefined;
  const handoffPlaceholder = inlineQuestion ? undefined : handoff.placeholder;
  useLayoutEffect(() => {
    if (!composerBridge) return;
    composerBridge.set(
      {
        // It shares the draft, so it hands off whenever the main box would.
        onSend: handoff.send
          ? (text, links, attachments) =>
              sendHandoff(handoff.send!, text, links, attachments)
          : sendFromComposer,
        onQueue: handoff.send
          ? (text, links, attachments) =>
              sendHandoff(handoff.send!, text, links, attachments)
          : queueFromComposer,
        ...(canStopFromComposer && { onStop: stopTurn }),
        onChangeSetting: changeSetting,
      },
      {
        agents: {
          agents: chatAgents?.choices,
          elsewhere: chatAgents?.elsewhere,
        },
        context,
        answering,
        answeringQuestion,
        questionPending: !handoff.picking && Boolean(questionDraft?.pending),
        denied: denied && pending.length === 0,
        stopping: chat.stopping || unconfirmedStart,
        accountNotice: inspectorMaximized ? accountNotice : null,
        handoff: handingOff ? handoff : undefined,
      },
    );
  });
  const steadySteerHead = useSteady(() => {
    const head = steerableQueued(chat);
    if (
      !editingBranch &&
      !recoverAccount &&
      !handingOff &&
      head &&
      turnRuns(chat) &&
      (addressed.get(head.id)?.id ?? null) === turnRecipient
    )
      void sendQueued(head.id).catch(() => {});
  });
  const canArrowUpFromEmpty =
    !isEditingBranch &&
    !hasAttachments &&
    (pending.length > 0 || (!answering && recalledMessage !== undefined));
  const steadyArrowUpFromEmpty = useSteady(() => {
    if (pending.length > 0) focusFirstChoice(dock.current);
    else if (recalledMessage !== undefined) draft.setText(recalledMessage, []);
  });
  const steadyStop = useSteady(stop);
  const steadyChangeSettingFromComposer = useSteady(changeSettingFromComposer);
  const composerLeadingChat = editingBranch ? branchChat : chat;
  const composerAgentName = onlyAgent(chatAgents);
  const composerShortcutActive = visible && !inspectorMaximized;
  const composerLeading = useMemo(
    () => (
      <MemoComposerControls
        agentName={composerAgentName}
        chat={composerLeadingChat}
        inputRef={messageBox}
        openers={openers}
        shortcutActive={composerShortcutActive}
        onChange={steadyChangeSettingFromComposer}
      />
    ),
    [
      composerAgentName,
      composerLeadingChat,
      openers,
      composerShortcutActive,
      steadyChangeSettingFromComposer,
    ],
  );
  const handoffLeading = !inlineQuestion && handoff.shownChat && (
    <MemoComposerControls
      agentName={handoff.destinationName}
      chat={handoff.shownChat}
      inputRef={messageBox}
      openers={openers}
      shortcutActive={composerShortcutActive}
      onChange={(setting, value) => handoff.onSetting({ [setting]: value })}
    />
  );
  const chatContext = chat.context;
  const composerBeforeStop = useMemo(
    () =>
      chatContext ? (
        <ContextCount
          chat={chat}
          context={chatContext}
          asOf={turnStartedAt}
          returnTo={messageBox}
        />
      ) : undefined,
    [chat, chatContext, turnStartedAt],
  );
  return (
    <AgentChatContext value={agentChat}>
      <AddressedContext value={addressed}>
        <TurnRecipientContext value={turnRecipient}>
          <OverlayBoundary element={body}>
            <div
              ref={setBody}
              className="chat-body"
              data-home={showComposer && homeAgent ? "" : undefined}
              data-discussion={showComposer && discussion ? "" : undefined}
              onKeyDown={onPaneKey}
            >
              {showLinkedStrip && !trashed && !picked && (
                <LinkedRecords
                  chat={chat}
                  asOf={turnStartedAt}
                  scrolled={scrolled}
                  onFailure={setFailure}
                />
              )}
              {quote && sourcePlace && (
                <div className="chat-pinned-quote">{quote(sourcePlace)}</div>
              )}
              <div className="chat-reading" ref={readingPane}>
                <ReadingContext value={reading}>
                  <div
                    ref={root}
                    className="chat-scroll q-scroll"
                    tabIndex={0}
                    aria-label="Conversation"
                    onScroll={(event) => {
                      onScroll();
                      setScrolled(event.currentTarget.scrollTop > 0);
                      scheduleFollowOutline();
                    }}
                  >
                    <Transcript
                      chat={chat}
                      items={items}
                      requests={agentRequests}
                      parts={parts}
                      actions={actions}
                      arrival={unread.arrival}
                      revealStep={pictureStep}
                      markerRef={marker}
                      contentRef={content}
                      lead={transcriptLead}
                      workingName={agentParts.running}
                      requestVisible={
                        issue.handles === "approval" ||
                        (showComposer && Boolean(shown))
                      }
                      trail={transcriptTrail}
                      picked={picked ?? undefined}
                      pickDisabled={submittingPick}
                      {...(!picked &&
                        !trashed &&
                        client.branchFromMessage && {
                          onEditMessage: startBranchEdit,
                        })}
                      onPick={steadyPickMessage}
                    />
                  </div>
                </ReadingContext>
                <ChatOutlineRail
                  turns={outline}
                  narrow={narrowOutline}
                  current={currentOutlineTurn ?? outline.at(-1)?.id}
                  onTurn={onOutlineTurn}
                  onAgent={onOutlineAgent}
                />
                <JumpToLatest
                  shown={!following}
                  items={items}
                  onJump={steadyJumpToLatest}
                />
              </div>
              <div className="chat-dock">
                {notice && <p className="chat-line chat-note">{notice}</p>}
                {chat.storage_problem && (
                  <ProblemNotice
                    problem={chat.storage_problem}
                    harness={harness}
                    onAction={onNotice}
                  />
                )}
                <div className="sr-only" aria-live="polite">
                  {submittingPick
                    ? "Resuming with picked messages…"
                    : pending[0]
                      ? pending.length > 1 &&
                        chat.has_composer &&
                        !picked &&
                        !trashed
                        ? ""
                        : requestLabel(
                            pending[0],
                            undefined,
                            requestAskerTitle(pending[0], chat.sub_agents),
                          )
                      : chat.stopping
                        ? "Stopping…"
                        : turnStatus(chat, items, parts)}
                </div>
                {changeLine && (
                  <p className="chat-fine" role="alert">
                    {changeLine}
                  </p>
                )}
                {arrival && (
                  <p className="chat-fine" role="alert">
                    {arrival}
                  </p>
                )}
                {failure && (
                  <FailureAlert
                    size="compact"
                    failure={failure.failure}
                    {...(failure.retry &&
                      (!failure.retryRequiresSend ||
                        !chat.problem?.blocks_send) && {
                        onRetry: failure.retry,
                      })}
                  />
                )}
                {picked ? (
                  <div className="chat-line">
                    <span>
                      Pick the messages to give the new session ·{" "}
                      {ofTotal(picked.size, pickableMessageCount)}. Only message
                      text is included.
                    </span>
                    <span className="chat-spacer" />
                    <Button
                      ref={pickCancelButton}
                      variant="ghost"
                      size="sm"
                      disabled={submittingPick}
                      onClick={cancelPicking}
                    >
                      Cancel
                    </Button>
                    <Button
                      size="sm"
                      disabled={picked.size === 0}
                      // Keep focus here so the pane still owns Escape while waiting.
                      aria-disabled={submittingPick || undefined}
                      onClick={resumePicked}
                    >
                      {submittingPick ? "Resuming…" : "Resume"}
                    </Button>
                  </div>
                ) : trashed ? (
                  <p className="chat-line chat-trash-notice">
                    <Trash2 size={16} aria-hidden />
                    <span>
                      In Trash. History, queued messages and files are kept.
                      Restoring won’t restart any work.
                    </span>
                  </p>
                ) : !chat.has_composer ? (
                  problem && (
                    <ProblemNotice
                      problem={problem}
                      harness={harness}
                      onAction={onNotice}
                      resumeButton={resumeButton}
                      folderPicker={folderPicker}
                    />
                  )
                ) : composerPaused ? (
                  <Card
                    variant="composer"
                    data-agent-paused=""
                    {...(pausedForAdvice && { ref: pausedCard, tabIndex: -1 })}
                  >
                    <span>{paused}</span>
                    <div className="flex flex-wrap justify-end gap-2">
                      {pausedForAdvice && (
                        <SwitchHarnessButton chatId={id} size="compact" />
                      )}
                      {onDiscussion && (
                        <Button
                          type="button"
                          variant="edge"
                          size="control"
                          onClick={onDiscussion}
                        >
                          <DesktopIcon name="MessageSquare" />
                          Comment only
                        </Button>
                      )}
                    </div>
                  </Card>
                ) : (
                  // One composed tray (CH-22): the problem notice, the request, the
                  // plan pill and the queue sit inside the composer's one ring, as
                  // sections split by hairlines on one 16px inner edge. The top part
                  // glides as one block when something arrives or leaves.
                  <div className="chat-tray" ref={setTray}>
                    {discussion &&
                      chatAgents?.answering &&
                      turnRuns(chat) &&
                      pending.length === 0 && (
                        <span role="status" className="sr-only">
                          {chatAgents.answering.name} is working
                        </span>
                      )}
                    {(() => {
                      // T-UB837 (variant B): what still runs floats as one pill per
                      // kind just above the composer, so the composer never moves.
                      const running: ReactNode[] = [];
                      if (runningAgents(chat) > 0) {
                        running.push(
                          <SubAgentStrip
                            waiting={waitingAgents}
                            key="strip"
                            agents={chat.sub_agents}
                            heldRef={stripFocus}
                            onOpen={(agent) =>
                              showSubAgent(agent.id, STRIP_OPENER)
                            }
                            onStop={(agent) =>
                              quietly(
                                client.stopSubAgent(id, agent.id),
                                `stop ${agent.title}`,
                              )
                            }
                          />,
                        );
                      }
                      if (liveTasks(chat).length > 0) {
                        running.push(
                          <BackgroundTaskPill
                            key="tasks"
                            chat={chat}
                            heldRef={taskFocus}
                            onOpen={(task, opener) =>
                              openPreview(
                                {
                                  kind: "background-task",
                                  taskId: task.id,
                                  title: taskTitle(task),
                                },
                                opener,
                              )
                            }
                            onStop={(task) =>
                              quietly(
                                client.stopBackgroundTask(id, task.id),
                                `stop ${taskTitle(task)}`,
                              )
                            }
                          />,
                        );
                      }
                      if (plan)
                        running.push(<PlanPill key="plan" item={plan} />);
                      if (running.length === 0) return null;
                      return (
                        <div
                          className="chat-tray-whisper chat-running"
                          role="group"
                          aria-label="Running in this Chat"
                        >
                          {running}
                        </div>
                      );
                    })()}
                    <DockSlot className="chat-tray-top">
                      {arrivalFailure && (
                        <WaitingCard
                          kind="notice"
                          role="alert"
                          title={arrivalFailure.title}
                          footer={
                            <>
                              <FailureDetails
                                details={arrivalFailure.details}
                              />
                              <span className="chat-spacer" />
                              <Button
                                type="button"
                                variant="ghost"
                                size="compact"
                                onClick={() => setArrivalFailure(null)}
                              >
                                Dismiss
                              </Button>
                            </>
                          }
                        >
                          <p>{arrivalFailure.sentence}</p>
                        </WaitingCard>
                      )}
                      {editingBranch?.error && (
                        <WaitingCard
                          kind="notice"
                          role="alert"
                          title="Couldn’t start a new Chat"
                          footer={
                            <>
                              <FailureDetails
                                details={editingBranch.error.details}
                              />
                              <span className="chat-spacer" />
                              <Button
                                type="button"
                                variant="ghost"
                                size="compact"
                                onClick={() =>
                                  setEditingBranch((current) =>
                                    current
                                      ? { ...current, error: null }
                                      : current,
                                  )
                                }
                              >
                                Dismiss
                              </Button>
                            </>
                          }
                        >
                          <p>{editingBranch.error.sentence}</p>
                        </WaitingCard>
                      )}
                      {chat.continue_at &&
                        !handingOff &&
                        (() => {
                          const full = scheduledContinueText(chat.continue_at);
                          const splitAt = full.indexOf(". ");
                          const lead =
                            splitAt >= 0 ? full.slice(0, splitAt + 1) : full;
                          const rest =
                            splitAt >= 0 ? full.slice(splitAt + 1) : "";
                          return (
                            <div
                              className="chat-line chat-continue-line"
                              role="status"
                              data-continue-scheduled=""
                            >
                              <Clock
                                size={14}
                                className="shrink-0"
                                aria-hidden
                              />
                              <span>
                                <strong className="chat-continue-lead">
                                  {lead}
                                </strong>
                                {rest}
                              </span>
                              <span className="chat-spacer" />
                              <SwitchHarnessButton chatId={id} size="compact" />
                              <Button
                                type="button"
                                variant="ghost"
                                size="compact"
                                onClick={() =>
                                  quietly(
                                    client.cancelContinue(id),
                                    "cancel scheduled continuation",
                                  )
                                }
                              >
                                Cancel
                              </Button>
                            </div>
                          );
                        })()}
                      {!problem && !recoverAccount && !chat.continue_at && (
                        <ChatUsageProblem
                          harnessId={chat.harness.id}
                          accountId={accountId}
                          model={resolvedModel(
                            chat.settings?.model?.options,
                            chat.settings?.model?.current,
                          )}
                        />
                      )}
                      <HeldReplyStatus chat={chat} />
                      {!handingOff && (
                        <PrivateReplies
                          chat={chat}
                          run={quietly}
                          onLeft={() => messageBox.current?.focus()}
                        />
                      )}
                      {problem &&
                        !handingOff &&
                        !needsCodexSignIn &&
                        issue.handles !== "problem" &&
                        !(
                          chat.continue_at && problem.kind === "usage_limit"
                        ) && (
                          <ProblemNotice
                            flat
                            problem={problem}
                            harness={harness}
                            onAction={onNotice}
                            resumeButton={resumeButton}
                            canStop={canStopFromComposer}
                            interrupted={interruptedRecovery}
                            folderPicker={folderPicker}
                            {...((problem.kind === "usage_limit" ||
                              problem.kind === "failed") && {
                              alternativeAction: (
                                <SwitchHarnessButton chatId={id} />
                              ),
                            })}
                          />
                        )}
                      <MemoActivityDock
                        chat={chat}
                        showQueue={false}
                        focusTarget={dockTarget}
                        selection={requestSelection}
                        focusFirst={
                          onRequestsAnswered && answeredRequestGone
                            ? claimAnswerFocus
                            : false
                        }
                        requests={pending}
                        {...(dockLead && { lead: dockLead })}
                        {...(dockAsker && { asker: dockAsker })}
                        dockRef={dock}
                        onAnswer={steadyAnswer}
                        composerQuestion={answering ? question?.id : undefined}
                        answerDrafts={answerDrafts}
                        questionDrafts={questionDrafts}
                        onAnswered={onDockAnswered}
                        onLeave={onDockLeave}
                      />
                      {!inspectorMaximized && accountNotice}
                    </DockSlot>
                    <HandoverChatContext value={handoverChat}>
                      <MemoComposer
                        retryRef={retrySend}
                        key={
                          editingBranch
                            ? `branch:${editingBranch.messageId}`
                            : id
                        }
                        inputRef={messageBox}
                        placeholderFor={
                          handoffPlaceholder
                            ? undefined
                            : composerPlaceholderFor
                        }
                        placeholder={
                          handoffPlaceholder ??
                          composerPlaceholder(
                            chat,
                            answeringForComposer,
                            deniedWithoutPending,
                            hasImages,
                          )
                        }
                        draft={editingBranch ? editingBranch.draft : draft}
                        allowEmptySubmit={branchHasKeptAttachments}
                        hasLineComments={!isEditingBranch && hasCommentDraft}
                        pictureComments={!isEditingBranch && hasPictureComments}
                        hasQuotes={!isEditingBranch && quotes.length > 0}
                        answeringQuestion={inlineQuestion}
                        mentions={mentions}
                        context={context}
                        turnRecipient={turnRecipient}
                        addressed={handoff.addressed}
                        queue={
                          handoff.queue ??
                          (chat.held?.length && !handoff.picking ? (
                            <>
                              <HeldMessages
                                chat={chat}
                                run={quietly}
                                onEdit={steadyEditQueued}
                                onRemove={steadyRemoveQueued}
                                onLeft={() => messageBox.current?.focus()}
                              />
                              {composerQueue}
                            </>
                          ) : (
                            composerQueue
                          ))
                        }
                        above={
                          <>
                            {composerAbove}
                            {handoff.line}
                          </>
                        }
                        controls={
                          handingOff && !inlineQuestion
                            ? (text, hasAttachments) =>
                                handoff.controls(text, hasAttachments) ??
                                composerControlsFn(text, hasAttachments)
                            : composerControlsFn
                        }
                        onSend={steadyComposerSend}
                        {...(!isEditingBranch && {
                          onQueue: steadyComposerQueue,
                        })}
                        onSteerHead={steadySteerHead}
                        {...(canArrowUpFromEmpty && {
                          onArrowUpFromEmpty: steadyArrowUpFromEmpty,
                        })}
                        {...(!isEditingBranch &&
                          canStopFromComposer && { onStop: steadyStop })}
                        stopLabel={stopWords(chat)}
                        stopKey={turnRuns(chat)}
                        stopping={chat.stopping || unconfirmedStart}
                        leading={handoffLeading || composerLeading}
                        {...(composerBeforeStop && {
                          beforeStop: composerBeforeStop,
                        })}
                      />
                    </HandoverChatContext>
                    {(() => {
                      const whisper: ReactNode[] = [];
                      // An Agent's Chat names the account in its menu.
                      if (
                        chat.harness.id === "codex" &&
                        chat.codex_account?.name &&
                        !discussion &&
                        !homeAgent
                      ) {
                        whisper.push(
                          <span
                            key="account"
                            data-chat-account=""
                            className="chat-fine inline-flex min-w-0 items-center gap-1.5"
                          >
                            <UserRound
                              size={14}
                              aria-hidden
                              className="shrink-0"
                            />
                            <span className="wrap-anywhere">
                              Account: {chat.codex_account.name}
                            </span>
                          </span>,
                        );
                      }
                      if (whisper.length === 0) return null;
                      return (
                        <div className="chat-tray-whisper">
                          {whisper.map((item, index) => (
                            <Fragment key={index}>
                              {index > 0 && (
                                <span
                                  className="chat-whisper-sep"
                                  aria-hidden="true"
                                >
                                  ·
                                </span>
                              )}
                              {item}
                            </Fragment>
                          ))}
                        </div>
                      );
                    })()}
                  </div>
                )}
              </div>
              <ResumeDialog
                open={resuming}
                onOpenChange={setResuming}
                harness={harness}
                messageCount={messageCount}
                sinceHandover={chat.messages_since_handover}
                onResume={(history) => client.resume(id, history)}
                onPickMessages={() => {
                  if (!pickInFlight.current) setPicked(new Set());
                }}
                pickReturnFocus={pickCancelButton}
              />
              {saving && (
                <SaveDocumentDialog
                  selection={saving}
                  onClose={() => setSaving(null)}
                  onSave={async (title) => {
                    const document = await client.saveAsDocument(
                      id,
                      saving.id,
                      title,
                      saving,
                    );
                    statusLine.show({
                      message: `Saved “${title}” to Documents`,
                      ...(openDocument && {
                        action: {
                          label: "Open",
                          run: () =>
                            openDocument(document, `Back to ${chat.title}`),
                        },
                      }),
                    });
                  }}
                />
              )}
            </div>
          </OverlayBoundary>
        </TurnRecipientContext>
      </AddressedContext>
    </AgentChatContext>
  );
}

/** Where a request from outside (a ticket's label) wants the pane: a sub-agent's view, or the Chat itself (`agent` null). `n` rises with each ask. */
export type ViewTarget = {
  agent: string | null;
  n: number;
  requestId?: string;
  messageId?: string;
};

/** What a tab beside a board draws in place of the Chat's header. */
export type ChatTabBarInfo = {
  chat: ChatState | undefined;
  /** What the turn is doing, or null between turns. */
  working: string | null;
  /** Unarchive or Restore, when the Chat needs bringing back. */
  retention: ReactNode;
};

/** One open Chat: its header, linked records, conversation and composer. */
function useDiscussionAgentChat<T extends object, P, R>(
  discussion: boolean,
  agentValue: T,
  discussionId: string | undefined,
  paused: P,
  results: R,
  contextSlot: HTMLElement | null,
  setContextSlot: (element: HTMLElement | null) => void,
) {
  return useMemo(
    () =>
      discussion
        ? {
            ...agentValue,
            discussion,
            discussionId,
            paused,
            results,
            contextSlot,
            setContextSlot,
          }
        : agentValue,
    [
      discussion,
      agentValue,
      discussionId,
      paused,
      results,
      contextSlot,
      setContextSlot,
    ],
  );
}

export const ChatDetail = memo(function ChatDetail({
  id,
  expanded,
  single,
  onExpand,
  onReturn,
  onClose,
  notice,
  crumb,
  focusRequest = false,
  onRequestsAnswered,
  title,
  target,
  returnLabel = "Chats",
  visible = true,
  heading,
  headerActions,
  homeAgent,
  quote,
  onDiscussion,
  discussionId,
  besideTicket,
  onInspectingChange,
  onNewChat,
  onBranched,
  tabBar,
}: {
  id: string;
  tabBar?: ((info: ChatTabBarInfo) => ReactNode) | undefined;
  /** Where a narrow window's way back goes: the list this Chat replaced. */
  returnLabel?: string;
  /** The title to show until the Chat is read, when the opener knows it. */
  title?: string | undefined;
  /** What ticketd says above the composer about this Chat, where it is open. */
  notice?: ReactNode | ((snapshot: ChatSnapshot) => ReactNode);
  /** The person asked for the full width. */
  expanded: boolean;
  /** The list is not beside this pane (expanded, or the window is narrow). */
  single: boolean;
  onExpand: () => void;
  onReturn: () => void;
  onClose: () => void;
  /** Back to where the Chat was opened from, such as its ticket. */
  crumb?: ReactNode;
  /** Opened from a notification: a pending request's title takes focus once shown. */
  focusRequest?: boolean;
  /** Inbox triage resumes after this view answers its final pending request. */
  onRequestsAnswered?: () => void;
  /** Asked from outside: open this sub-agent's view, or leave any view for the Chat. */
  target?: ViewTarget;
  /** The Chat is on screen. A hidden Chat holds no Back layer. */
  visible?: boolean;
  /** Ticket opened from this Chat to render in the right Artifact Inspector. */
  besideTicket?: BesideTicketProps | undefined;
  onInspectingChange?: ((inspecting: boolean) => void) | undefined;
  onNewChat?: () => void;
  /** Shows the Chat an edited message started; Chats opens it otherwise. */
  onBranched?: (chatId: string) => void;
  /** Takes the mark and title's place: an Agent's Home names the Agent. */
  heading?: ReactNode;
  headerActions?: ReactNode;
  /** The Agent whose Home Chat this is. */
  homeAgent?: HomeAgent | undefined;
  /** Draws the quoted source above the scrolling transcript. */
  quote?: (place: AgentWork) => ReactNode;
  /** Back to the discussion this Chat answers. */
  onDiscussion?: (() => void) | undefined;
  /** The discussion this Chat answers. */
  discussionId?: string | undefined;
}) {
  const client = useChatClient();
  const { requestChat } = useChatRequests();
  const { registry: tabsRegistry } = useMainObjectTabs();
  const tabs = useMemo(
    () => tabsRegistry.forOwner({ kind: "chat", id }),
    [tabsRegistry, id],
  );
  const tabsSnapshot = useSyncExternalStore(tabs.subscribe, tabs.snapshot);
  const mainTabs = useOptionalMainObjectTabs();
  const sharedPanel = useMainObjectPanelState(mainTabs);
  const selectedTab = tabsSnapshot.open.find(
    (tab) => tab.key === tabsSnapshot.active,
  );
  const previewActive = tabsSnapshot.active !== null;
  const newDesignSelected = selectedTab?.kind === "new-design";
  // The saved Artifact replaces the waiting tab without moving the divider.
  const [savedDesign, setSavedDesign] = useState<string>();
  const justSaved =
    selectedTab?.kind === "record" &&
    selectedTab.recordKind === "artifact" &&
    selectedTab.id === savedDesign;
  const minMainWidth =
    newDesignSelected || justSaved ? MIN_NEW_DESIGN_CHAT_WIDTH : MIN_MAIN_WIDTH;
  const [layoutWidth, setLayoutWidth] = useState(0);
  const [localPanelWidth, setLocalPanelWidth] =
    useState<number>(readTabsPanelWidth);
  const preferredPanelWidth = mainTabs ? sharedPanel.width : localPanelWidth;
  const panelWidth = clampTabsPanelWidth(
    preferredPanelWidth,
    layoutWidth,
    minMainWidth,
  );
  const pendingRestoreRef = useRef<
    "back" | "close" | "return-from-tabs" | "review-draft" | null
  >(null);
  const ticketBeside = Boolean(besideTicket?.reference);
  const besideContext = useContext(BesideTicket) !== null;
  // A Chat inside a record starts on its transcript even if it has kept tabs.
  const beside = besideContext && !besideTicket;
  const [besidePreview, setBesidePreview] = useState(false);
  const hasOwnTabs = visible && !beside;
  const ownTabs = useTabsPanelShown({
    store: hasOwnTabs ? tabs : null,
    open: hasOwnTabs && (mainTabs ? sharedPanel.open : tabsSnapshot.panelOpen),
    canvasWidth: layoutWidth,
    panelWidth,
    minMainWidth,
    // The Chats list folds as Tabs opens, so the width on arrival isn't final.
    arriveOnTabs: true,
    onHide: () => {
      if (!ticketBeside && document.activeElement === document.body)
        pendingRestoreRef.current = "return-from-tabs";
    },
  });
  const tabsAvailable = beside
    ? visible && besidePreview && previewActive
    : hasOwnTabs && (ticketBeside || ownTabs.shown);
  const fitsOnePane =
    beside ||
    remainingMainWidth(layoutWidth, true, panelWidth, 0, minMainWidth) <
      minMainWidth;
  const narrowNewDesign = tabsAvailable && newDesignSelected && fitsOnePane;
  const { snapshot, error, retry, history, loadEarlier } = useChat(id, visible);
  const items = snapshot?.items;
  const rawPendingRequests = useMemo(() => {
    if (!items) return EMPTY_REQUESTS;
    const filtered = items.filter(
      (item): item is PendingRequest =>
        item.kind === "request" && item.state === "pending",
    );
    return filtered.length === 0 ? EMPTY_REQUESTS : filtered;
  }, [items]);
  const [stablePendingRequests, setStablePendingRequests] =
    useState<PendingRequest[]>(EMPTY_REQUESTS);
  const pendingRequests = sameRequests(
    stablePendingRequests,
    rawPendingRequests,
  )
    ? stablePendingRequests
    : rawPendingRequests;
  if (pendingRequests !== stablePendingRequests) {
    setStablePendingRequests(pendingRequests);
  }
  const pendingQuestions = pendingRequests.filter(
    (request) => request.request === "question",
  );
  const [questionsWhenDesignOpened, setQuestionsWhenDesignOpened] =
    useState<ReadonlySet<string> | null>(null);
  // A new question brings Chat forward even if the person opened the waiting canvas.
  const hasNewQuestion = pendingQuestions.some(
    (request) =>
      questionsWhenDesignOpened && !questionsWhenDesignOpened.has(request.id),
  );
  if (questionsWhenDesignOpened && (!narrowNewDesign || hasNewQuestion))
    setQuestionsWhenDesignOpened(null);
  // Keep the canvas mounted when Chat takes the only available pane.
  const tabsBehindChat =
    narrowNewDesign && (!questionsWhenDesignOpened || hasNewQuestion);
  const tabsPanelOpen = tabsAvailable && !tabsBehindChat;
  const setTabsPanelOpen = (open: boolean) => {
    if (open && narrowNewDesign) {
      setQuestionsWhenDesignOpened(
        new Set(pendingQuestions.map((request) => request.id)),
      );
      return;
    }
    if (beside) {
      setBesidePreview(open);
      return;
    }
    if (open) ownTabs.showHere();
    tabs.setPanelOpen(open);
    mainTabs?.registry.setPanelOpen(open);
  };
  const inspecting = tabsAvailable;
  useLayoutEffect(() => {
    onInspectingChange?.(inspecting);
  }, [inspecting, onInspectingChange]);
  useLayoutEffect(
    () => () => {
      onInspectingChange?.(false);
    },
    [id, onInspectingChange],
  );

  const terminalOwner = useMemo<MainObjectOwner>(
    () => ({ kind: "chat", id }),
    [id],
  );
  const { runningCount: runningTerminals } = useOwnerTerminals(
    terminalOwner,
    visible && !beside,
  );

  const openBrowserTabForChat = useCallback(
    (url: string) => {
      openBrowserTab(tabs, url);
      mainTabs?.registry.setPanelOpen(true);
    },
    [mainTabs, tabs],
  );

  const [composerBridge] = useState(createInspectorComposerBridge);

  const historyControl = snapshot?.earlier && history && (
    <EarlierMessages history={history} loadEarlier={loadEarlier} />
  );
  const [failure, setFailure] = useState<ChatFailureNotice | null>(null);
  const [linking, setLinking] = useState(false);
  const chat = snapshot?.chat;
  const chatNotice =
    typeof notice === "function" ? snapshot && notice(snapshot) : notice;
  // Wait the standard UI delay on top of the host's threshold before showing "Saving history".
  const savingSlowly = useWaitingDelay(Boolean(chat?.saving_history));
  const agents = chat?.sub_agents;
  const screenshotItems = textDeltaRoot(items ?? EMPTY_ITEMS);
  const subAgentPictures = useMemo(() => {
    const byOwner = new Map<string, StepPicture[]>();
    for (const { owner, picture } of stepScreenshots(screenshotItems)) {
      if (!owner || !picture.width || !picture.height) continue;
      const pictures = byOwner.get(owner);
      if (pictures) pictures.push(picture);
      else byOwner.set(owner, [picture]);
    }
    return byOwner;
  }, [screenshotItems]);
  const chatQueue = chat?.queue;
  const chatAgentsKey = useMemo(() => {
    const parts: string[] = [];
    if (chatQueue?.length) {
      for (const queued of chatQueue) parts.push(`q:${queued.id}`);
    }
    if (items?.length) {
      for (const item of items) {
        if (item.kind === "user") parts.push(`u:${item.id}`);
      }
    }
    return parts.join(",");
  }, [chatQueue, items]);
  const chatAgents = useChatAgents(client, id, chatAgentsKey);
  // Who the header names: the Agent words with no recipient go to, which is who
  // the composer shows until the person picks another.
  const answering = chatAgents?.answering;
  const headerAgents = useAgentRecords(Boolean(answering && !heading));
  const headerAgent = answering && headerAgents?.get(answering.id);
  const headerHandle = answering?.handle;
  const backgroundTasks = chat?.background_tasks;
  const harnessName = chat?.harness.name ?? "";
  const taskContext = useMemo<BackgroundTasks>(
    () => ({
      tasks: backgroundTasks ?? [],
      harness: harnessName,
      owner: (agent) => agents?.find((one) => one.id === agent)?.title ?? null,
    }),
    [backgroundTasks, harnessName, agents],
  );
  const { branches, approvalCount, pathTo } = useMemo(
    () => agentBranches(agents ?? [], pendingRequests),
    [agents, pendingRequests],
  );
  const sidebarId = useId();
  const layout = useRef<HTMLDivElement>(null);
  const [layoutElement, setLayoutElement] = useState<HTMLDivElement | null>(
    null,
  );
  const setPreferredPanelWidth = useCallback(
    (nextWidth: number) => {
      if (mainTabs) mainTabs.registry.setPanelWidth(nextWidth);
      else setLocalPanelWidth(nextWidth);
    },
    [mainTabs],
  );
  const sidebarToggle = useRef<HTMLButtonElement>(null);
  const connectLayout = useCallback((element: HTMLDivElement | null) => {
    layout.current = element;
    setLayoutElement(element);
    if (element) {
      const measured = Math.round(
        element.clientWidth || element.getBoundingClientRect().width,
      );
      setLayoutWidth(measured);
    }
  }, []);
  useLayoutEffect(() => {
    if (!layoutElement) return;
    const sync = (next?: number) => {
      const measured = Math.round(
        next ||
          layoutElement.clientWidth ||
          layoutElement.getBoundingClientRect().width,
      );
      setLayoutWidth((previous) =>
        previous === measured ? previous : measured,
      );
    };
    sync();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      sync(entry?.contentRect.width);
    });
    observer.observe(layoutElement);
    return () => observer.disconnect();
  }, [layoutElement]);
  const fileOpener = useRef<{
    chatId: string;
    element?: HTMLElement;
    card?: HTMLElement;
    taskId?: string;
    transcript?: { element: HTMLElement; top: number };
  } | null>(null);
  const restoreFileFocus = useCallback(
    (startFocus = document.activeElement) => {
      const origin =
        fileOpener.current?.chatId === id ? fileOpener.current : null;
      if (origin?.transcript?.element.isConnected) {
        origin.transcript.element.scrollTop = origin.transcript.top;
      }
      function focusMoved() {
        const active = document.activeElement;
        return (
          active !== null &&
          active !== document.body &&
          active !== startFocus &&
          !active.closest(
            '[data-tabs-panel], .chat-inspector, [hidden], [inert], [aria-hidden="true"]',
          )
        );
      }
      function focusOpener() {
        const element = origin?.element?.isConnected
          ? origin.element
          : origin?.card?.querySelector<HTMLElement>("button, a[href]");
        if (
          !element?.isConnected ||
          element.closest('[hidden], [inert], [aria-hidden="true"]')
        ) {
          return false;
        }
        element.focus({ preventScroll: true });
        return document.activeElement === element;
      }
      if (focusMoved()) return false;
      if (focusOpener()) return true;
      requestAnimationFrame(() => {
        // The Sheet can still hide the transcript during the closing commit.
        if (
          fileOpener.current !== origin ||
          focusMoved() ||
          document.activeElement?.closest(".chat-pane form.chat-composer") ||
          focusOpener()
        )
          return;
        layout.current
          ?.querySelector<HTMLElement>("#chat-heading")
          ?.focus({ preventScroll: true });
      });
      return false;
    },
    [id],
  );
  const rememberRecordOpener = useCallback(() => {
    const focused = document.activeElement;
    const context = focused?.closest(
      '[data-slot="popover-content"][aria-label="Chat context"]',
    );
    const trigger =
      context &&
      Array.from(
        layout.current?.querySelectorAll<HTMLButtonElement>(
          "[data-context][aria-controls]",
        ) ?? [],
      ).find((button) => button.getAttribute("aria-controls") === context.id);
    const element = trigger || focused;
    if (
      !(element instanceof HTMLElement) ||
      !layout.current?.contains(element) ||
      element.closest("[data-tabs-panel]")
    )
      return;
    const scroller = element.closest<HTMLElement>(".chat-scroll");
    fileOpener.current = {
      chatId: id,
      element,
      ...(scroller && {
        transcript: { element: scroller, top: scroller.scrollTop },
      }),
    };
  }, [id]);
  const detailsDocked = isDetailsDockedPopover(
    layoutWidth,
    tabsPanelOpen,
    panelWidth,
  );
  const [openedByDetails, setOpenedByDetails] = useState(false);
  if (!inspecting && openedByDetails) {
    setOpenedByDetails(false);
  }
  const chatOwnerKey = mainObjectKey("chat", id);
  const [sidebarPrefState, setSidebarPrefState] = useState<{
    ownerKey: string;
    value: boolean | undefined;
  }>(() => ({
    ownerKey: chatOwnerKey,
    value: readDetailsPreference(chatOwnerKey),
  }));
  if (sidebarPrefState.ownerKey !== chatOwnerKey) {
    setSidebarPrefState({
      ownerKey: chatOwnerKey,
      value: readDetailsPreference(chatOwnerKey),
    });
  }
  const sidebarPreference = sidebarPrefState.value;
  const setSidebarPreference = useCallback(
    (next: boolean | undefined) => {
      if (next !== undefined) writeDetailsPreference(chatOwnerKey, next);
      setSidebarPrefState({ ownerKey: chatOwnerKey, value: next });
    },
    [chatOwnerKey],
  );
  const [dockedPreference, setDockedPreference] = useState<boolean>();
  const outerOpenTicket = useContext(TicketNavigation);
  const outerOpenInAll = useContext(AllTicketsNavigation);
  const outerOpenPlan = useContext(PlanNavigation);
  const chatRecordTabsEnabled = Boolean(
    !beside &&
    returnLabel !== "Inbox" &&
    (mainTabs?.extensions.stageRenderers?.record ||
      mainTabs?.extensions.recordContext),
  );
  const openTicketFromChat = useCallback(
    (reference: string, options?: RecordClickOptions) => {
      if (chatRecordTabsEnabled) {
        if (options?.promote) {
          if (mainTabs?.extensions.recordContext) {
            mainTabs.extensions.recordContext.onPromoteRecord({
              recordKind: "ticket",
              reference,
              ...(options.title && { title: options.title }),
            });
          } else if (outerOpenInAll) {
            outerOpenInAll(reference);
          } else {
            outerOpenTicket?.(reference, options);
          }
          return;
        }
        rememberRecordOpener();
        tabs.open(
          {
            kind: "record",
            recordKind: "ticket",
            id: reference,
            reference,
            title: options?.title ?? reference,
          },
          options?.keep ? { keep: true } : undefined,
        );
        mainTabs?.registry.setPanelOpen(true);
        return;
      }
      outerOpenTicket?.(reference, options);
    },
    [
      chatRecordTabsEnabled,
      mainTabs,
      outerOpenInAll,
      outerOpenTicket,
      rememberRecordOpener,
      tabs,
    ],
  );
  const openArtifactFromChat = useCallback(
    (request: ArtifactTabRequest) => {
      rememberRecordOpener();
      openArtifactTab(tabs, request);
      mainTabs?.registry.setPanelOpen(true);
    },
    [mainTabs, rememberRecordOpener, tabs],
  );
  const openPlanFromChat = useCallback(
    (planId: string, options?: RecordClickOptions) => {
      const planTitle =
        options?.title ??
        mainTabs?.extensions.recordContext?.plans.find(
          (item) => item.id === planId,
        )?.name ??
        "Plan";
      if (chatRecordTabsEnabled) {
        if (options?.promote) {
          if (mainTabs?.extensions.recordContext) {
            mainTabs.extensions.recordContext.onPromoteRecord({
              recordKind: "plan",
              id: planId,
              title: planTitle,
            });
          } else {
            outerOpenPlan?.(planId, options);
          }
          return;
        }
        rememberRecordOpener();
        tabs.open(
          {
            kind: "record",
            recordKind: "plan",
            id: planId,
            title: planTitle,
          },
          options?.keep ? { keep: true } : undefined,
        );
        mainTabs?.registry.setPanelOpen(true);
        return;
      }
      outerOpenPlan?.(planId, options);
    },
    [
      chatRecordTabsEnabled,
      mainTabs,
      outerOpenPlan,
      rememberRecordOpener,
      tabs,
    ],
  );
  const [treeStateChatId, setTreeStateChatId] = useState(id);
  const [treeState, setTreeState] = useState<AgentTreeState>(() => ({
    filter: "all",
    showEarlier: false,
    earlierTasks: new Set(),
  }));
  if (treeStateChatId !== id) {
    setTreeStateChatId(id);
    setTreeState({
      filter: "all",
      showEarlier: false,
      earlierTasks: new Set(),
    });
  }
  const showPreview = useCallback<OpenChatFile>(
    (file, opener, messageFiles = []) => {
      const scroller = opener?.closest<HTMLElement>(".chat-scroll");
      const card = opener?.closest<HTMLElement>("[data-chat-file-opener]");
      const transcript = scroller && {
        element: scroller,
        top: scroller.scrollTop,
      };
      fileOpener.current = {
        chatId: id,
        ...(opener && { element: opener }),
        ...(card && { card }),
        ...(transcript && { transcript }),
        ...(file.kind === "background-task" &&
          opener?.dataset.chatTaskId === file.taskId && {
            taskId: file.taskId,
          }),
      };
      const fromDetails = Boolean(
        opener?.closest("[data-chat-sidebar], [data-details-popover]"),
      );
      if (!opener?.closest(".chat-inspector")) {
        setOpenedByDetails(fromDetails);
      }
      tabs.open(file, { messageFiles });
      if (beside) setBesidePreview(true);
      else mainTabs?.registry.setPanelOpen(true);
      if (
        fromDetails &&
        isDetailsDockedPopover(layoutWidth, true, panelWidth)
      ) {
        setDockedPreference(false);
        if (detailsDocked) setSidebarPreference(false);
        requestAnimationFrame(() =>
          focusChatFilePreview(
            layout.current?.querySelector<HTMLElement>(
              "[data-chat-file-preview]",
            ) ?? null,
          ),
        );
      }
    },
    [
      id,
      tabs,
      beside,
      setBesidePreview,
      mainTabs,
      layoutWidth,
      panelWidth,
      detailsDocked,
      setSidebarPreference,
    ],
  );

  const pendingFile = useRef(0);
  const openPreview = useCallback<OpenChatFile>(
    (file, opener, group, options) => {
      const request = ++pendingFile.current;
      const event = options?.activation;
      if (file.kind !== "file" || !event) {
        showPreview(file, opener, group);
        return;
      }
      // Only the current top-level control can request an unscoped read.
      if (
        !opener?.isConnected ||
        opener.ownerDocument !== document ||
        window !== window.top ||
        !event.isTrusted ||
        event.type !== "click" ||
        !event.composedPath().includes(opener)
      )
        return;
      const selection = tabs.snapshot();
      const { path } = file;
      const reveal = (result: ClickedResult) => {
        const target = clickedFileTarget(client, id, file, request, result);
        if (
          request !== pendingFile.current ||
          !opener.isConnected ||
          selection !== tabs.snapshot()
        ) {
          target[releaseFileTab]?.();
          return;
        }
        showPreview(target, opener, group ?? [file]);
      };
      void client.previewClickedFile(id, path).then(
        (value) => {
          if (value) reveal({ value });
        },
        (error: unknown) => reveal({ error }),
      );
    },
    [client, id, tabs, showPreview],
  );

  const openDocumentInChatTabs = useCallback<MainObjectDocumentOpener>(
    (documentId, options) => {
      const linked = snapshot?.chat.links.find(
        (record) => record.kind === "document" && record.id === documentId,
      );
      const title =
        options?.title?.trim() || linked?.title?.trim() || "Document";
      rememberRecordOpener();
      tabs.open(
        { kind: "document", id: documentId, title },
        {
          messageFiles: [],
          ...(options?.keep !== undefined && { keep: options.keep }),
        },
      );
      mainTabs?.registry.setPanelOpen(true);
    },
    [snapshot?.chat.links, tabs, mainTabs, rememberRecordOpener],
  );

  const activeTab = tabsPanelOpen ? selectedTab : undefined;
  const activeChatDocumentId =
    activeTab?.kind === "document" ? activeTab.id : null;

  const compactLinks = useNarrowPane(layout, 561);
  const narrowLinksViewport = useNarrowLinksViewport();
  const linkedTickets = chat?.links.filter((link) => link.kind === "ticket");
  const headerTicket =
    !tabBar &&
    !beside &&
    chat?.retention !== "trashed" &&
    (chatRecordTabsEnabled || outerOpenTicket) &&
    linkedTickets?.[0];
  const showLinkedStrip =
    !headerTicket && (compactLinks || narrowLinksViewport);
  const compact = detailsDocked;
  const [prevDetailsDocked, setPrevDetailsDocked] = useState(detailsDocked);
  const [prevTabsPanelOpen, setPrevTabsPanelOpen] = useState(tabsPanelOpen);
  const ticketRef = besideTicket?.reference;
  const [prevTicketRef, setPrevTicketRef] = useState(ticketRef);
  const enteredDocked = !prevDetailsDocked && detailsDocked;
  const tabsJustOpened = !prevTabsPanelOpen && tabsPanelOpen;
  const ticketJustOpened = Boolean(ticketRef) && prevTicketRef !== ticketRef;
  if (
    prevDetailsDocked !== detailsDocked ||
    prevTabsPanelOpen !== tabsPanelOpen ||
    prevTicketRef !== ticketRef
  ) {
    setPrevDetailsDocked(detailsDocked);
    setPrevTabsPanelOpen(tabsPanelOpen);
    setPrevTicketRef(ticketRef);
    if (!detailsDocked) {
      setDockedPreference(undefined);
    } else if (enteredDocked || tabsJustOpened || ticketJustOpened) {
      // Stepping into docked mode (resize, opening Tabs, or a linked ticket)
      // steps Details aside quietly instead of ambushing with a dialog.
      setDockedPreference(false);
    }
  }
  const detailsOpen =
    !beside &&
    visible &&
    Boolean(
      detailsDocked
        ? (dockedPreference ?? false)
        : (sidebarPreference ?? false),
    );
  const drawerOpen = detailsOpen && detailsDocked;
  const [inspectorMaximized, setInspectorMaximized] = useState(false);
  if (!tabsPanelOpen && inspectorMaximized) {
    setInspectorMaximized(false);
  }
  const singlePaneTabs = tabsPanelOpen && fitsOnePane;
  const maximized = tabsPanelOpen && (singlePaneTabs || inspectorMaximized);
  function returnFromTabs(
    destination: "return-from-tabs" | "review-draft" = "return-from-tabs",
  ) {
    pendingRestoreRef.current =
      besideTicket && destination === "return-from-tabs" ? null : destination;
    setTabsPanelOpen(false);
    besideTicket?.onClose("dismiss");
  }
  const toggleTabsLayout = useSteady(() => {
    if (narrowNewDesign) {
      setQuestionsWhenDesignOpened(null);
    } else if (singlePaneTabs) returnFromTabs();
    else setInspectorMaximized((current) => !current);
  });
  useLayoutEffect(() => {
    const focused = document.activeElement;
    if (
      tabsBehindChat &&
      (focused === document.body || focused?.closest("[data-tabs-panel]"))
    ) {
      const root = layout.current;
      const destination =
        root?.querySelector<HTMLElement>('[data-request="question"]') ??
        root?.querySelector<HTMLElement>("[data-tabs-toggle]");
      destination?.focus({ preventScroll: true });
    }
  }, [tabsBehindChat]);
  const closeTab = useSteady((key: string) => {
    const closing = tabsSnapshot.open.find((tab) => tab.key === key);
    if (
      closing?.kind === "record" &&
      closing.recordKind === "artifact" &&
      closing.id === savedDesign
    )
      setSavedDesign(undefined);
    tabs.close(key);
    if (
      tabsPanelOpen &&
      !besideTicket?.reference &&
      tabs.snapshot().open.length === 0
    ) {
      returnFromTabs();
    }
  });
  const showReviewDraft = useSteady(() => returnFromTabs("review-draft"));
  const openTabsPanel = useSteady(() => setTabsPanelOpen(true));
  useTabsShortcuts({
    enabled: visible && !beside && Boolean(snapshot),
    panelOpen: tabsPanelOpen,
    hasActiveTab:
      tabsSnapshot.open.length > 0 || Boolean(besideTicket?.reference),
    tabCount: tabsSnapshot.open.length + (besideTicket?.reference ? 1 : 0),
    ...terminalShortcuts(tabs, {
      folder: snapshot?.chat.folder.path,
      openPanel: () => mainTabs?.registry.setPanelOpen(true),
    }),
    onCloseActiveTab: () => {
      const current = tabs.snapshot();
      const activeKey = current.active ?? current.open[0]?.key ?? null;
      if (!activeKey) {
        if (besideTicket?.reference) {
          besideTicket.onClose("dismiss");
        }
        return;
      }
      closeTab(activeKey);
    },
    onSelectTabIndex: (index) => {
      const current = tabs.snapshot();
      const target = current.open[index];
      if (target) {
        tabs.select(target.key);
      }
    },
  });
  useLayoutEffect(() => {
    if (inspecting) return;
    const pendingRestore = pendingRestoreRef.current;
    if (!pendingRestore) return;
    if (pendingRestore === "review-draft") {
      pendingRestoreRef.current = null;
      const composer = layout.current?.querySelector<HTMLTextAreaElement>(
        ".chat-pane form.chat-composer textarea",
      );
      if (composer) {
        composer.focus({ preventScroll: true });
        composer.setSelectionRange(
          composer.value.length,
          composer.value.length,
        );
      }
      return;
    }
    if (pendingRestore === "return-from-tabs") {
      // The Chat list restores its split width on the first frame after Tabs closes.
      const focusAtReturn = document.activeElement;
      let frame = window.requestAnimationFrame(() => {
        frame = window.requestAnimationFrame(() => {
          pendingRestoreRef.current = null;
          restoreFileFocus(focusAtReturn);
        });
      });
      return () => window.cancelAnimationFrame(frame);
    }
    if (pendingRestore === "back") {
      // The inspector drawer and the details rail use different breakpoints.
      const frame = window.requestAnimationFrame(() => {
        pendingRestoreRef.current = null;
        const active = document.activeElement;
        if (
          active instanceof HTMLElement &&
          active !== document.body &&
          active !== sidebarToggle.current &&
          !active.matches('[data-slot="resizable-handle"]') &&
          !active.closest(".chat-inspector")
        ) {
          return;
        }
        const sidebar = layout.current?.querySelector<HTMLElement>(
          '[data-chat-sidebar][data-mode="details"]',
        );
        const origin =
          fileOpener.current?.chatId === id ? fileOpener.current : undefined;
        const opener = origin?.taskId
          ? Array.from(
              sidebar?.querySelectorAll<HTMLButtonElement>(
                "[data-chat-task-id]",
              ) ?? [],
            ).find((row) => row.dataset.chatTaskId === origin.taskId)
          : origin?.element;
        if (
          opener?.isConnected &&
          sidebar?.contains(opener) &&
          !opener.closest('[hidden], [inert], [aria-hidden="true"]')
        ) {
          opener.focus({ preventScroll: true });
          return;
        }
        sidebar
          ?.querySelector<HTMLElement>("[data-chat-sidebar-heading]")
          ?.focus({ preventScroll: true });
      });
      return () => window.cancelAnimationFrame(frame);
    }
    pendingRestoreRef.current = null;
    restoreFileFocus();
  }, [id, compact, inspecting, restoreFileFocus]);
  const rawToggleSignal = useMemo(
    () => (chat ? detailsSignal(chat, approvalCount) : null),
    [chat, approvalCount],
  );
  const toggleSignal = !detailsOpen ? rawToggleSignal : null;
  // The dot is for the person only: a question or an approval, never a failure.
  const anyNeedsAttention = Boolean(
    !detailsOpen &&
    chat &&
    (approvalCount > 0 ||
      chat.activity === "waiting" ||
      chat.problem?.kind === "uncertain_delivery" ||
      pendingRequests.length > 0),
  );
  const closeSidebar = useSteady(() => {
    if (detailsDocked) setDockedPreference(false);
    setSidebarPreference(false);
    if (!compact) sidebarToggle.current?.focus({ preventScroll: true });
  });
  const backToDetails = useSteady(() => {
    pendingRestoreRef.current = "back";
    setInspectorMaximized(false);
    setSidebarPreference(true);
    setDockedPreference(true);
    setOpenedByDetails(false);
    tabs.select(null);
    besideTicket?.onClose("back");
  });
  function closeInspector(hideSidebar = true) {
    const shouldRestoreFile =
      previewActive &&
      (!besideTicket?.reference ||
        Boolean(document.activeElement?.closest("[data-chat-file-preview]")));
    pendingRestoreRef.current = shouldRestoreFile ? "close" : null;
    setInspectorMaximized(false);
    if (hideSidebar) {
      if (detailsDocked) setDockedPreference(false);
      else setSidebarPreference(false);
    }
    setOpenedByDetails(false);
    tabs.select(null);
    besideTicket?.onClose("dismiss");
  }
  const [selected, setSelected] = useState<string | null>(null);
  const [pictureStep, setPictureStep] = useState<{
    step: string;
    owner: string | null;
  }>();
  const showPictureStep = useSteady((step: string, owner: string | null) => {
    if (maximized) {
      setInspectorMaximized(false);
      if (singlePaneTabs) setTabsPanelOpen(false);
    }
    setSelected(owner);
    setPictureStep({ step, owner });
  });
  const [requestTarget, setRequestTarget] = useState<{
    id: string;
    n: number;
  }>();
  const [messageTarget, setMessageTarget] = useState<{
    id: string;
    n: number;
  }>();
  const [taken, setTaken] = useState(0);
  if (target && chat && taken !== target.n) {
    setTaken(target.n);
    setSelected(target.agent);
    setRequestTarget(
      target.requestId ? { id: target.requestId, n: target.n } : undefined,
    );
    setMessageTarget(
      target.messageId ? { id: target.messageId, n: target.n } : undefined,
    );
  }
  const lastTarget = useRef(0);
  useLayoutEffect(() => {
    if (lastTarget.current === taken) return;
    lastTarget.current = taken;
    tabs.select(null);
  }, [taken, tabs]);
  const path = selected ? pathTo(selected) : [];
  const current = path.at(-1);
  const view =
    chat && snapshot && current
      ? subAgentView(chat, snapshot.items, current.id, undefined, path)
      : undefined;
  const headerStatus =
    !view && chat
      ? chat.problem?.kind === "stop_unconfirmed" && !chat.problem.past
        ? "Stop not confirmed"
        : chat.stopping
          ? "Stopping"
          : null
      : null;
  const compactHeader = showLinkedStrip;
  const main = useMemo(() => {
    if (!chat || !items) return undefined;
    // The transcript and Find share the active Main Chat's loaded turns.
    const loaded = mainItems(items);
    // A message just sent shows its turn starting at once (LIVE-6).
    const display = asStarting(chat, loaded);
    return { items: loaded, parts: turns(loaded, display), chat: display };
  }, [chat, items]);
  const canFind = visible && !drawerOpen && !maximized && Boolean(snapshot);
  const find = useChatSearch(
    view?.parts ?? main?.parts,
    chat,
    canFind,
    Boolean(view),
  );
  const searchClosedAt = useRef(-Infinity);
  const closeFind = () => {
    searchClosedAt.current = performance.now();
    find.close(
      layout.current?.querySelector<HTMLButtonElement>("[data-chat-actions]") ??
        null,
    );
  };
  const drop = useChatFileDrop(
    layout,
    Boolean(
      visible &&
      !view &&
      !drawerOpen &&
      !maximized &&
      chat?.has_composer &&
      chat.retention !== "trashed",
    ),
    client,
    draftOf(client, id),
  );
  const searchKey = (event: KeyboardEvent<HTMLElement>) => {
    if (
      !canFind ||
      event.defaultPrevented ||
      event.nativeEvent.isComposing ||
      event.keyCode === 229 ||
      !(event.target instanceof Node) ||
      !event.currentTarget.contains(event.target) ||
      document.querySelector(LAYER)
    )
      return;
    // Keep Tabs panel (TextStage find / diff review) and Details popover keyboard handling isolated from center Find in Chat.
    if (
      event.target instanceof Element &&
      event.target.closest(
        "[data-chat-sidebar], [data-tabs-panel], [data-details-popover]",
      )
    ) {
      return;
    }
    if (matchesShortcut(event, "chat-find")) {
      event.preventDefault();
      event.stopPropagation();
      find.open();
    } else if (event.key === "Escape" && find.search) {
      event.preventDefault();
      event.stopPropagation();
      closeFind();
    }
  };
  const openers = useRef(
    new Map<string, { from: string | null; row: string }>(),
  );
  const returning = useRef<string | null>(null);
  const from = current?.id ?? null;
  const showSubAgent = useCallback<ShowSubAgent>(
    (agent, row) => {
      if (agent === selected) {
        if (tabs.snapshot().active !== null) {
          tabs.select(null);
          restoreFileFocus();
        }
        return;
      }
      tabs.select(null);
      setRequestTarget(undefined);
      openers.current.set(agent, { from: selected, row });
      setSelected(agent);
    },
    [selected, tabs, restoreFileFocus, setRequestTarget, setSelected],
  );
  const openSubAgent = useCallback(
    (item: ItemOf<"sub_agent">) => showSubAgent(item.sub_agent, item.id),
    [showSubAgent],
  );
  function goToAncestor(agent: string | null) {
    if (!current) {
      if (inspecting) closeInspector(false);
      return;
    }
    tabs.select(null);
    const next = path[path.findIndex((part) => part.id === agent) + 1];
    const opener = [
      openers.current.get(current.id),
      next && openers.current.get(next.id),
    ].find((entry) => entry?.from === agent);
    returning.current = opener?.row ?? "";
    setRequestTarget(undefined);
    setSelected(agent);
  }
  const parent = path.at(-2)?.id ?? null;
  // When a linked ticket is open in window history, only maximized Tabs panel intercepts closeBackLayer so Back/Forward owns the ticket step.
  useBackLayer(
    besideContext
      ? !beside && visible && maximized
      : visible && (maximized || drawerOpen || Boolean(current)),
    () => {
      if (maximized) {
        if (dispatchInspectorEscape(layout.current)) return;
        toggleTabsLayout();
      } else if (drawerOpen) {
        closeSidebar();
      } else {
        goToAncestor(parent);
      }
    },
  );
  // In WebKit/WKWebView clicking a Tabs panel, header, or sub-agent control can leave focus on document.body; handle unfocused Escape cleanly.
  const handleWindowInspectorEscape = useEffectEvent(
    (event: globalThis.KeyboardEvent) => {
      if (
        event.key !== "Escape" ||
        event.defaultPrevented ||
        event.isComposing ||
        event.keyCode === 229 ||
        document.querySelector(LAYER)
      ) {
        return;
      }
      const target = event.target instanceof Node ? event.target : null;
      const root = layout.current;
      if (!root || root.contains(target)) return;
      if (target && !target.contains(root)) return;
      event.preventDefault();
      if (maximized) {
        if (dispatchInspectorEscape(layout.current)) return;
        toggleTabsLayout();
      } else if (find.search !== null) {
        closeFind();
      } else if (view && !drawerOpen) {
        goToAncestor(null);
      }
    },
  );
  const windowInspectorEscapeActive =
    visible &&
    !beside &&
    (maximized || find.search !== null || (Boolean(view) && !drawerOpen));
  useEffect(() => {
    if (!windowInspectorEscapeActive) return;
    const onKeyDown = (event: globalThis.KeyboardEvent) =>
      handleWindowInspectorEscape(event);
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [windowInspectorEscapeActive]);
  const lastPictureStep = useRef(pictureStep);
  useLayoutEffect(() => {
    const row = returning.current;
    returning.current = null;
    const jumpingToPictureStep = lastPictureStep.current !== pictureStep;
    lastPictureStep.current = pictureStep;
    // The transcript focuses the requested Step before this layout effect runs.
    if (jumpingToPictureStep || (row === null && !from)) return;
    const region = layout.current;
    const opener =
      row &&
      [
        ...(region?.querySelectorAll<HTMLElement>("[data-sub-agent]") ?? []),
      ].find(
        (one) =>
          one.dataset.subAgent === row &&
          !one.closest('[hidden], [inert], [aria-hidden="true"]'),
      );
    (opener || region?.querySelector<HTMLElement>("#chat-heading"))?.focus({
      preventScroll: true,
    });
  }, [from, pictureStep]);
  const actionsOf = useMemo<TranscriptActions>(
    () => ({
      saveAsDocument: () => {},
      savePlan: () => {},
      openFile: (path) => client.openFile(id, path),
      exportAttachment: (file) => client.exportAttachment(id, file),
      openPreview,
      openSubAgent,
      showSubAgent,
    }),
    [client, id, openPreview, openSubAgent, showSubAgent],
  );
  const retain = (name: string, action: () => Promise<void>): void =>
    void action().then(
      () => setFailure(null),
      (reason: unknown) =>
        setFailure(chatFailure(reason, name, () => retain(name, action))),
    );
  // The tab bar's own state; the pane's header no longer says it.
  const headerWorking =
    !view &&
    (chat?.activity === "working" || rawToggleSignal?.signal === "working");
  const workingWords =
    chat?.problem?.kind === "stop_unconfirmed" && !chat.problem.past
      ? "Stop not confirmed"
      : chat?.stopping
        ? "Stopping"
        : "Working";
  /* Bringing a Chat back is the pane's one primary, archived or trashed
    alike (CH-07). */
  const retentionActions = !view && (
    <>
      {chat?.retention === "archived" && (
        <Button
          size="sm"
          data-retention-action="unarchive"
          onClick={() =>
            retain("unarchive the Chat", () => client.unarchive(id))
          }
        >
          Unarchive
        </Button>
      )}
      {chat?.retention === "trashed" && (
        <Button
          size="sm"
          data-retention-action="restore"
          onClick={() => retain("restore the Chat", () => client.restore(id))}
        >
          Restore
        </Button>
      )}
    </>
  );
  // A tab draws its own bar; a sub-agent's view keeps the header's way back.
  const barShown = Boolean(tabBar && !view);
  const failureAlert = failure && (
    <FailureAlert
      size="compact"
      failure={failure.failure}
      {...(failure.retry && { onRetry: failure.retry })}
    />
  );
  const selectPopoverAgent = useSteady((agent: string | null) => {
    if (agent === null) goToAncestor(null);
    else showSubAgent(agent, `tree:${agent}`);
    closeSidebar();
  });
  const selectColumnAgent = useSteady((agent: string | null) => {
    if (agent === null) goToAncestor(null);
    else showSubAgent(agent, `tree:${agent}`);
  });
  const onTicketFromDetails = useSteady(() => setDockedPreference(false));
  const onToggleSidebarMaximize = useSteady(() =>
    setInspectorMaximized((current) => !current),
  );
  const onCloseSidebarInspector = useSteady(() => closeInspector(true));
  const pane = (
    <section
      className="ticket-detail chat-pane relative"
      aria-labelledby="chat-heading"
      data-expanded={expanded ? "" : undefined}
      inert={maximized || undefined}
    >
      <div
        className={barShown ? "hidden" : "detail-header"}
        data-chat-header=""
        data-chat-navigation={!heading && !view ? "" : undefined}
        data-chat-compact={compactHeader ? "" : undefined}
      >
        <div className="detail-title-group">
          {view ? (
            <ChatBreadcrumbs
              crumb={crumb}
              chatTitle={chat?.title ?? (title || "Chat")}
              ancestors={view.ancestors}
              agent={view.agent}
              onSelect={goToAncestor}
            />
          ) : (
            <>
              {crumb}
              {chatAgents?.follows && (
                <ContinuedLink chat={chatAgents.follows} back />
              )}
              {!crumb && single && !expanded && !beside && (
                <ReturnCrumb
                  origin={returnLabel}
                  separator={false}
                  onReturn={onReturn}
                />
              )}
              {heading}
              {!heading &&
                chat &&
                (headerAgent ? (
                  <span
                    className="chat-head-mark"
                    role="img"
                    aria-label={headerAgent.name}
                  >
                    <AgentFace agent={headerAgent} size={18} />
                  </span>
                ) : (
                  <HarnessMark
                    harness={chat.harness.id}
                    {...(chat.harness.mark_id && {
                      markId: chat.harness.mark_id,
                    })}
                    name={chat.harness.name}
                    className="chat-head-mark"
                  />
                ))}
              {/* The full title, only while the header cuts it. */}
              {!heading && (
                <Tooltip
                  content={chat?.title ?? (title || "Chat")}
                  overflowOnly
                >
                  <h2
                    id="chat-heading"
                    className="chat-head-title"
                    tabIndex={-1}
                  >
                    {chat?.title ?? (title || "Chat")}
                  </h2>
                </Tooltip>
              )}
              {!heading && headerHandle && (
                <span className={headerAgent ? "sr-only" : "chat-recipient"}>
                  @{headerHandle}
                </span>
              )}
              {headerStatus && !onDiscussion && (
                <span
                  className="chat-head-status"
                  role="status"
                  data-working=""
                >
                  <Spinner size={12} aria-hidden="true" />
                  <span>{headerStatus}</span>
                </span>
              )}
              {/* A slow history save, beside the title where nothing moves;
                quick saves never show. */}
              <Presence>
                {savingSlowly && (
                  <Appear key="saving" className="flex flex-none">
                    <Tooltip content="Kept on this computer. ticketd adds the latest replies to the Workspace as soon as it can.">
                      <span className="chat-fine chat-save-status" tabIndex={0}>
                        <Spinner size={12} aria-hidden />
                        <span className="chat-save-label">Saving history</span>
                      </span>
                    </Tooltip>
                  </Appear>
                )}
              </Presence>
              <span className="sr-only" role="status">
                {savingSlowly ? "Saving Chat history" : ""}
              </span>
            </>
          )}
        </div>
        <div className="detail-actions">
          {!view && chat ? (
            <>
              <ChatActionsMenu
                chat={chat}
                label="Chat actions"
                onResult={setFailure}
                {...(chat.retention !== "trashed" && {
                  handOff: (
                    <HandOffRows chatId={id} held={Boolean(chat.handover)} />
                  ),
                })}
                {...((onDiscussion || homeAgent) && {
                  extra: (
                    <AgentSettingsMenu
                      chat={chat}
                      onChange={(setting, value) =>
                        retain("change the setting", async () => {
                          await client.changeSetting(id, setting, value);
                        })
                      }
                    />
                  ),
                })}
                {...(chat.retention !== "trashed" && {
                  onLink: () => setLinking(true),
                })}
                {...(canFind && { onFind: find.open })}
                {...(!beside && {
                  expanded,
                  single,
                  onExpand,
                  onReturn,
                  onClose,
                })}
              />
              {chat.retention !== "trashed" && (
                <LinkPicker
                  linked={chat.links}
                  anchorClassName="chat-link-anchor"
                  open={linking}
                  onOpenChange={setLinking}
                  onPick={(record) =>
                    retain(`link ${record.title}`, () =>
                      client.addLink(id, { kind: record.kind, id: record.id }),
                    )
                  }
                />
              )}
            </>
          ) : (
            <ChatPaneMenu
              {...(canFind && { onFind: find.open })}
              {...(!beside && {
                expanded,
                single,
                onExpand,
                onReturn,
                onClose,
              })}
            />
          )}
          {!view && headerActions}
          {retentionActions}
          {!view && headerTicket && (
            <RecordChip
              record={headerTicket}
              headerTicket={{
                extra: (linkedTickets?.length ?? 1) - 1,
                active:
                  besideTicket?.reference === headerTicket.reference ||
                  (activeTab?.kind === "record" &&
                    activeTab.recordKind === "ticket" &&
                    activeTab.reference === headerTicket.reference),
                onDismiss: returnFromTabs,
              }}
            />
          )}
          {!beside && snapshot && (
            <>
              <IconButton
                ref={sidebarToggle}
                type="button"
                data-details-toggle=""
                data-badged=""
                variant="ghost"
                size="icon-compact"
                label={
                  detailsOpen
                    ? "Details"
                    : toggleSignal
                      ? `Details. ${
                          anyNeedsAttention &&
                          toggleSignal.signal !== "attention"
                            ? `${toggleSignal.words}, needs attention`
                            : toggleSignal.words
                        }`
                      : anyNeedsAttention
                        ? `Details, ${
                            approvalCount > 0
                              ? "approval needed"
                              : "needs attention"
                          }`
                        : "Details"
                }
                tooltipLabel={
                  detailsOpen
                    ? "Hide Details"
                    : toggleSignal
                      ? anyNeedsAttention && toggleSignal.signal !== "attention"
                        ? `${toggleSignal.words} · Needs attention`
                        : toggleSignal.words
                      : anyNeedsAttention
                        ? approvalCount > 0
                          ? "Details · Approval needed"
                          : "Details · Needs attention"
                        : "Show Details"
                }
                aria-pressed={detailsOpen}
                aria-controls={detailsOpen ? sidebarId : undefined}
                aria-expanded={detailsOpen}
                aria-haspopup={detailsDocked ? "dialog" : undefined}
                onClick={() =>
                  detailsDocked
                    ? setDockedPreference(!detailsOpen)
                    : setSidebarPreference(!detailsOpen)
                }
              >
                <DesktopIcon name="List" />
                {anyNeedsAttention && <StatusDot tone="attention" size={6} />}
              </IconButton>
              <IconButton
                type="button"
                data-tabs-toggle=""
                data-badged=""
                variant="ghost"
                size="icon-compact"
                label={
                  runningTerminals > 0
                    ? `Tabs, ${
                        runningTerminals === 1
                          ? "1 terminal running"
                          : `${runningTerminals} terminals running`
                      }`
                    : "Tabs"
                }
                tooltipLabel={
                  runningTerminals > 0
                    ? `${tabsPanelOpen ? "Hide Tabs" : "Show Tabs"} · ${
                        runningTerminals === 1
                          ? "1 terminal running"
                          : `${runningTerminals} terminals running`
                      }`
                    : tabsPanelOpen
                      ? "Hide Tabs"
                      : "Show Tabs"
                }
                shortcut={shortcutLabel("tabs-open-terminal")}
                aria-pressed={tabsPanelOpen}
                aria-expanded={tabsPanelOpen}
                onClick={() => {
                  const nextOpen = !tabsPanelOpen;
                  if (besideTicket && tabsPanelOpen) {
                    besideTicket.onClose("dismiss");
                  }
                  setTabsPanelOpen(nextOpen);
                }}
              >
                <DesktopIcon name="PanelRight" />
                {(runningTerminals > 0 ||
                  mainTabs?.extensions.hasRunningTerminal?.({
                    kind: "chat",
                    id,
                  })) && <StatusDot tone="monitoring" size={6} />}
              </IconButton>
            </>
          )}
          {onDiscussion && (
            <IconButton
              type="button"
              variant="ghost"
              size="icon-control"
              label="Return to discussion"
              onClick={onDiscussion}
            >
              <DesktopIcon name="Minimize2" />
            </IconButton>
          )}
        </div>
        {!barShown && failureAlert}
      </div>
      {barShown && (
        <>
          {tabBar?.({
            chat,
            working: headerWorking ? workingWords : null,
            retention: retentionActions,
          })}
          {failureAlert}
        </>
      )}
      {drop.failure && (
        <p className="px-3 py-2 text-sm text-muted-foreground" role="alert">
          {drop.failure}
        </p>
      )}
      {error && !snapshot && <FailureState failure={error} onRetry={retry} />}
      {error && snapshot && <FailureAlert failure={error} onRetry={retry} />}
      {!snapshot && !error && (
        <div
          className="chat-opening text-muted-foreground"
          role="status"
          aria-label="Opening the Chat"
          aria-busy="true"
        >
          <span className="sr-only">Opening the Chat…</span>
          <Spinner size={18} aria-hidden="true" />
        </div>
      )}
      {snapshot && (
        <SubAgentPicturesContext value={subAgentPictures}>
          {canFind && find.search && (
            <ChatSearchBar
              inputRef={find.input}
              query={find.search.query}
              count={find.count}
              index={find.index}
              onQuery={find.write}
              onMove={find.move}
              onClose={closeFind}
            />
          )}
          {view && (
            <SubAgentView
              key={`${id}/${view.agent.id}`}
              view={view}
              actions={actionsOf}
              historyControl={historyControl}
              historyStart={snapshot.history_start ?? null}
              revealStep={
                pictureStep?.owner === selected ? pictureStep : undefined
              }
              tray={{
                items: snapshot.items,
                target: requestTarget,
                onReview: (agent, requestId) => {
                  if (agent)
                    openers.current.set(agent, { from, row: "needs-you" });
                  if (!agent) returning.current = "";
                  setSelected(agent);
                  setRequestTarget((previous) => ({
                    id: requestId,
                    n: (previous?.n ?? 0) + 1,
                  }));
                },
              }}
            />
          )}
          {!view && main && (
            <Conversation
              key={id}
              snapshot={snapshot}
              {...main}
              pendingRequests={pendingRequests}
              historyControl={historyControl}
              history={history}
              loadEarlier={loadEarlier}
              focusRequest={focusRequest}
              requestTarget={requestTarget}
              messageTarget={messageTarget}
              pictureStep={
                pictureStep?.owner === selected ? pictureStep : undefined
              }
              {...(onRequestsAnswered && { onRequestsAnswered })}
              notice={chatNotice}
              openSubAgent={openSubAgent}
              showSubAgent={showSubAgent}
              openPreview={openPreview}
              searchClosedAt={searchClosedAt}
              showLinkedStrip={
                showLinkedStrip ||
                Boolean(view && (compactLinks || narrowLinksViewport))
              }
              inspectorMaximized={maximized}
              chatAgents={chatAgents}
              homeAgent={homeAgent}
              quote={quote}
              onDiscussion={onDiscussion}
              discussionId={discussionId}
              openResultTicket={openTicketFromChat}
              composerBridge={composerBridge}
              onNewChat={onNewChat ?? (() => requestChat({ kind: "new" }))}
              onBranched={onBranched}
              onOpenChat={(chatId, messageId, retention) =>
                requestChat({
                  kind: "open",
                  chatId,
                  retention: retention ?? "active",
                  ...(messageId && { messageId }),
                })
              }
              visible={visible}
            />
          )}
        </SubAgentPicturesContext>
      )}
      {drop.over && (
        <div
          className="pointer-events-none absolute inset-2 z-10 grid place-items-center rounded-lg bg-accent/85 text-accent-foreground outline-2 outline-dashed outline-ring"
          role="status"
        >
          Drop files to attach
        </div>
      )}
      {snapshot && !beside && detailsOpen && detailsDocked && (
        <RightChatSidebar
          id={sidebarId}
          snapshot={snapshot}
          tabStore={tabs}
          onPreview={openPreview}
          branches={branches}
          selected={from}
          select={selectPopoverAgent}
          open
          detailsMode="popover"
          beside={beside || Boolean(besideTicket?.reference)}
          inspecting={false}
          openedFromDetails={false}
          compact
          maximized={false}
          drawerHost={null}
          returnFocus={sidebarToggle}
          close={closeSidebar}
          onTicketFromDetails={onTicketFromDetails}
          onBackToDetails={backToDetails}
          onToggleMaximize={onToggleSidebarMaximize}
          onCloseInspector={onCloseSidebarInspector}
          treeState={treeState}
          onTreeStateChange={setTreeState}
        />
      )}
    </section>
  );
  const openTicketSteady = useSteady(openTicketFromChat);
  const openPlanSteady = useSteady(openPlanFromChat);
  const presentationRegionVisible = useContext(ChatPresentationVisible);
  const presentationVisible = visible && presentationRegionVisible;
  // Back on show, the first draw holds all that was missed: only what follows it arrives.
  const following = useDeferredValue(presentationVisible);
  const columnSidebarOpen = detailsOpen && !detailsDocked;
  const snapshotChat = snapshot?.chat;
  const snapshotEarlier = snapshot?.earlier;
  const snapshotHistoryStart = snapshot?.history_start;
  const closedSnapshot = useMemo<ChatSnapshot | undefined>(() => {
    if (!snapshotChat) return undefined;
    return {
      chat: snapshotChat,
      items: EMPTY_ITEMS,
      earlier: snapshotEarlier ?? false,
      ...(snapshotHistoryStart !== undefined && {
        history_start: snapshotHistoryStart,
      }),
      cursor: 0,
    };
  }, [snapshotChat, snapshotEarlier, snapshotHistoryStart]);
  const renderNewTabControl = mainTabs?.extensions.renderNewTabControl;
  const chatTitle = chat?.title;
  const chatNewTabControl = useMemo(
    () =>
      renderNewTabControl?.({
        owner: {
          kind: "chat",
          id,
          ...(chatTitle && { label: chatTitle }),
        },
        openPanel: openTabsPanel,
      }),
    [renderNewTabControl, id, chatTitle, openTabsPanel],
  );
  const body = (
    <MainObjectDocumentNavigationProvider
      openDocument={!beside ? openDocumentInChatTabs : null}
      activeDocumentId={activeChatDocumentId}
    >
      <ChatSearchContext value={canFind ? find.search : null}>
        <ChatPresentationVisible value={presentationVisible && following}>
          {pane}
        </ChatPresentationVisible>
      </ChatSearchContext>
      {snapshot && closedSnapshot && (
        <RightChatSidebar
          id={sidebarId}
          snapshot={columnSidebarOpen ? snapshot : closedSnapshot}
          visible={presentationVisible}
          tabStore={tabs}
          onPreview={openPreview}
          branches={columnSidebarOpen ? branches : EMPTY_BRANCHES}
          selected={from}
          select={selectColumnAgent}
          open={columnSidebarOpen}
          detailsMode="column"
          beside={beside || Boolean(besideTicket?.reference)}
          inspecting={false}
          openedFromDetails={false}
          compact={false}
          maximized={false}
          drawerHost={null}
          returnFocus={sidebarToggle}
          close={closeSidebar}
          onTicketFromDetails={onTicketFromDetails}
          onBackToDetails={backToDetails}
          onToggleMaximize={onToggleSidebarMaximize}
          onCloseInspector={onCloseSidebarInspector}
          treeState={treeState}
          onTreeStateChange={setTreeState}
        />
      )}
      {snapshot && closedSnapshot && (!beside || tabsAvailable) && (
        <ChatTabsPanel
          open={tabsAvailable}
          hidden={tabsBehindChat}
          snapshot={tabsPanelOpen ? snapshot : closedSnapshot}
          store={tabs}
          width={panelWidth}
          canvasWidth={layoutWidth}
          minMainWidth={minMainWidth}
          onDesignSaved={setSavedDesign}
          expanded={maximized}
          returnTo={singlePaneTabs ? snapshot.chat.title : undefined}
          onWidthChange={setPreferredPanelWidth}
          onToggleExpand={toggleTabsLayout}
          onCloseTab={closeTab}
          onShowReviewDraft={singlePaneTabs ? showReviewDraft : undefined}
          onShowPictureStep={showPictureStep}
          onLoadEarlier={loadEarlier}
          loadingEarlier={history?.loading}
          besideTicket={besideTicket}
          allowFloatingComposer={
            !singlePaneTabs &&
            !view &&
            Boolean(chat?.has_composer) &&
            chat?.retention !== "trashed"
          }
          canReview={
            !view &&
            Boolean(chat?.has_composer) &&
            chat?.retention !== "trashed"
          }
          composerBridge={composerBridge.store}
          newTabControl={beside ? undefined : chatNewTabControl}
          emptyState={mainTabs?.extensions.emptyState}
        />
      )}
    </MainObjectDocumentNavigationProvider>
  );
  return (
    <div
      className="chat-layout"
      data-inspector-maximized={maximized ? "" : undefined}
      ref={connectLayout}
      {...drop.props}
      onKeyDownCapture={searchKey}
      onKeyDown={
        !drawerOpen && ((!beside && view) || maximized)
          ? (event) => {
              if (
                event.key === "Escape" &&
                (event.defaultPrevented ||
                  (maximized && isInspectorEditableTarget(event.target)))
              ) {
                return;
              }
              if (maximized) {
                if (
                  event.key === "Escape" &&
                  !event.nativeEvent.isComposing &&
                  !document.querySelector(LAYER)
                ) {
                  event.preventDefault();
                  event.stopPropagation();
                  if (dispatchInspectorEscape(layout.current)) {
                    return;
                  }
                  toggleTabsLayout();
                }
                return;
              }
              backKey(event, () =>
                goToAncestor(event.key === "Escape" ? null : parent),
              );
            }
          : undefined
      }
    >
      <TicketNavigation.Provider
        value={chatRecordTabsEnabled ? openTicketSteady : outerOpenTicket}
      >
        <PlanNavigation.Provider
          value={chatRecordTabsEnabled ? openPlanSteady : outerOpenPlan}
        >
          <BackgroundTasksContext value={taskContext}>
            <WebLinkNavigationProvider
              onOpenInApp={!beside ? openBrowserTabForChat : null}
            >
              <ArtifactTabLinks
                onOpen={chatRecordTabsEnabled ? openArtifactFromChat : null}
                chatId={id}
              >
                <CurrentFileOpener value={openPreview}>
                  <LineCommentRecipient value={answering?.id ?? null}>
                    {body}
                  </LineCommentRecipient>
                </CurrentFileOpener>
              </ArtifactTabLinks>
            </WebLinkNavigationProvider>
          </BackgroundTasksContext>
        </PlanNavigation.Provider>
      </TicketNavigation.Provider>
    </div>
  );
});
