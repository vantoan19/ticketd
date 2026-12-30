import { failureText } from "@/lib/api/describe-failure";
import {
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  FileText,
  Folder,
  FolderX,
  GitBranch,
  Layers,
} from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  PopoverFooter,
  PopoverFooterRow,
} from "@/components/ui/popover-footer";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import { useCopy } from "@/components/ui/use-copy";
import { useStatusLine } from "@/components/ui/use-status-line";
import { fileManagerName } from "@/lib/platform";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { FolderRows } from "@/features/chats/chat-menus";
import { useChatMenuActions } from "@/features/chats/chat-menu-actions";
import { PathText } from "@/components/ui/path-text";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import {
  useChatClient,
  type ChatState,
  type ContextUsage,
} from "@/features/chats/client";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useChatRequests } from "@/features/chats/use-chats";
import { ProjectNavigation } from "@/features/documents/navigation";
import type { Document } from "@/features/documents/api";
import { ChatGuideEditor } from "@/features/chats/ChatGuideEditor";
import { useOpenChatGuide } from "@/features/chats/use-open-chat-guide";
import {
  firstLinks,
  orderedLinks,
  contextLabel,
  folderLabel,
} from "@/features/chats/model";
import { LinkPicker, RecordChip } from "@/features/chats/LinkPicker";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { useChatGitStatus } from "@/features/chats/chat-git";
import {
  useAgentChecks,
  useTrackedCodexAccounts,
} from "@/features/chats/harness-store";
import "./chat-git.css";
import { chatFailure, type ChatFailureNotice } from "./failure";
import {
  clockTime,
  contextWords,
  preciseTokens,
  tokens,
} from "@/features/chats/reports";

/** A check that has not answered by then reads as "Couldn't check". */
const CHECK_TIMEOUT_MS = 8_000;

/** The folder's Project icon, else the folder; a missing folder says so. */
function FolderLead({ chat }: { chat: ChatState }) {
  if (chat.folder.missing) return <FolderX aria-hidden />;
  if (chat.folder.project) return <ProjectIcon project={chat.folder.project} />;
  return <Folder aria-hidden />;
}

export function FolderGroup({ chat }: { chat: ChatState }) {
  const { copied, copy } = useCopy();
  const menu = useChatMenuActions();
  const navigateSettings = useContext(SettingsNavigation);
  const { status: gitStatus } = useChatGitStatus(chat);
  const { folder } = chat;
  const branch =
    folder.branch ??
    (gitStatus?.is_git_repo && gitStatus.branch
      ? {
          kind: gitStatus.detached
            ? ("detached" as const)
            : ("branch" as const),
          name: gitStatus.branch,
        }
      : undefined);
  const showGitStats =
    Boolean(gitStatus?.is_git_repo) &&
    ((gitStatus?.ahead ?? 0) > 0 || (gitStatus?.dirty_count ?? 0) > 0);
  return (
    <ContextMenuTarget
      label={`${folderLabel(folder)} folder actions`}
      menu={() => (
        <FolderRows
          path={folder.path}
          branch={branch?.name ?? undefined}
          missing={folder.missing}
          actions={menu}
          onManage={
            navigateSettings ? () => navigateSettings("files") : undefined
          }
        />
      )}
    >
      <section aria-label="Folder">
        <span className="chat-pop-section-title">Folder &amp; Git</span>
        <div className="chat-pop-title">
          <span className="chat-pop-line">
            <FolderLead chat={chat} />
            <span className="chat-pop-truncate">{folderLabel(folder)}</span>
          </span>
          <IconButton
            size="icon-compact"
            label={copied ? "Copied" : "Copy path"}
            onClick={() => void copy("Path", folder.path)}
          >
            {copied ? <Check aria-hidden /> : <Copy aria-hidden />}
          </IconButton>
        </div>
        {/* A folder ticketd keeps says so; its scratch path means nothing to
          read, and Copy still gives it (LIVE2-6). */}
        {!folder.managed && <PathText path={folder.path} layout="folder" />}
        {branch &&
          (branch.name ? (
            <p className="chat-pop-branch">
              <GitBranch aria-hidden />
              {branch.kind === "detached" && <span>Detached at</span>}
              {/* Right-to-left puts the ellipsis at the start: the end of a
                branch name tells branches apart. */}
              <span className="chat-pop-branch-name">
                <bdo dir="ltr">{branch.name}</bdo>
              </span>
              {showGitStats && gitStatus && (
                <span className="chat-git-branch-stats">
                  {gitStatus.ahead > 0 && (
                    <span className="chat-git-ahead">{`↑${gitStatus.ahead}`}</span>
                  )}
                  {gitStatus.dirty_count > 0 && (
                    <span className="chat-git-dirty">{`${gitStatus.dirty_count} changed`}</span>
                  )}
                </span>
              )}
            </p>
          ) : (
            <small>Couldn’t read the branch</small>
          ))}
        {folder.missing && <small>Not found on this computer</small>}
        {folder.managed && <small>Kept by ticketd for this Chat</small>}
      </section>
    </ContextMenuTarget>
  );
}

function HarnessGroup({ chat }: { chat: ChatState }) {
  const id = chat.harness.id;
  const { checks, checkAgain } = useAgentChecks();
  const accountId = id === "codex" ? chat.codex_account?.id : undefined;
  const profiles = useTrackedCodexAccounts(accountId ? [accountId] : []);
  const profile = accountId ? profiles.get(accountId) : undefined;
  const found = accountId
    ? profile?.status
    : checks.harnesses.find((item) => item.id === id);
  const waiting =
    !found &&
    (accountId
      ? !profile?.removed
      : checks.phase === "idle" || checks.phase === "loading");
  const [timedOut, setTimedOut] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    if (!waiting) return;
    const timer = setTimeout(() => setTimedOut(true), CHECK_TIMEOUT_MS);
    return () => clearTimeout(timer);
  }, [waiting, attempt]);
  const status =
    !accountId && checks.phase === "failed"
      ? null
      : (found ?? (waiting && !timedOut ? undefined : null));
  const word = status?.word;
  const ready = status != null && !word;
  const version = status?.version;
  const executable = status?.path;
  const markId = chat.harness.mark_id ?? status?.mark_id;
  return (
    <section aria-label="Harness">
      <div className="chat-pop-harness">
        <span className="chat-pop-line">
          <HarnessMark
            harness={id}
            {...(markId && { markId })}
            name={chat.harness.name}
            decorative
          />
          <span className="chat-pop-truncate">{chat.harness.name}</span>
        </span>
        <span className="chat-pop-status" role="status">
          {profile?.removed ? (
            "Account removed"
          ) : status === undefined || checks.forcing ? (
            "Checking…"
          ) : status ? (
            <>
              {(!word || word.dot) && (
                <StatusDot tone={word ? "attention" : "positive"} size={6} />
              )}
              {word?.word ?? "Signed in"}
            </>
          ) : (
            "Couldn't check"
          )}
        </span>
      </div>
      {version || executable ? (
        // The version stays whole; a long executable path shortens in its
        // middle, with the full path in its tooltip (NAV-05).
        <small className="chat-mono chat-pop-found">
          {version && <span className="chat-pop-version">{version}</span>}
          {version && executable && <span aria-hidden="true"> · </span>}
          {executable && <PathText path={executable} layout="folder" />}
        </small>
      ) : (
        // The version line's place while the first check runs, so the
        // popover does not grow when it answers (LIVE2-7).
        status === undefined && (
          <span className="chat-skeleton chat-pop-skeleton-line" aria-hidden />
        )
      )}
      {!ready && !profile?.removed && status !== undefined && (
        <Button
          variant="ghost"
          size="xs"
          data-recheck=""
          disabled={checks.forcing}
          onClick={() => {
            setTimedOut(false);
            setAttempt((previous) => previous + 1);
            void checkAgain();
          }}
        >
          Check again
        </Button>
      )}
    </section>
  );
}

export function ContextGroup({
  context,
  asOf,
  groupRef,
}: {
  context: ContextUsage;
  /** When the turn the person is looking at began; an older report says when it is from. */
  asOf?: string | undefined;
  groupRef?: RefObject<HTMLElement | null> | undefined;
}) {
  const [details, setDetails] = useState(false);
  const detailsId = useId();
  const words = contextWords(context);
  const started = asOf ? new Date(asOf).getTime() : NaN;
  const stale = !Number.isNaN(started) && context.at < started;
  const size = Math.max(context.window, 1);
  const compactsAt =
    context.compacts_at != null && context.compacts_at < context.window
      ? (context.compacts_at / size) * 100
      : null;
  const note = [
    `${words.percent}% used`,
    context.compacted_at != null
      ? `Compacted at ${clockTime(context.compacted_at)}`
      : context.compacts_at != null &&
        `Compacts near ${tokens(context.compacts_at)}`,
    stale && `As of ${clockTime(context.at)}`,
  ]
    .filter(Boolean)
    .join(" · ");
  const categories = [...context.categories].sort(
    (a, b) => b.tokens - a.tokens,
  );
  return (
    <section
      ref={groupRef}
      role="group"
      aria-label="Context"
      tabIndex={-1}
      className="chat-pop-context"
      data-full={words.full ? "" : undefined}
    >
      <p className="chat-pop-context-head">
        <span>Context</span>
        <span className="chat-mono">
          {tokens(context.used)} / {tokens(context.window)}
        </span>
      </p>
      <div className="chat-pop-meter" aria-hidden>
        <span
          className="chat-pop-meter-fill"
          style={{ width: `${words.percent}%` }}
        />
        {/* The compaction point only matters once it is near (LIVE2-6). */}
        {compactsAt != null && words.full && (
          <span
            className="chat-pop-meter-tick"
            style={{ left: `${compactsAt}%` }}
          />
        )}
      </div>
      <small className="chat-pop-context-note">{note}</small>
      {categories.length > 0 && (
        <>
          <Button
            variant="ghost"
            size="xs"
            data-details=""
            aria-expanded={details}
            aria-controls={detailsId}
            onClick={() => setDetails((open) => !open)}
          >
            Details
            {details ? (
              <ChevronDown aria-hidden />
            ) : (
              <ChevronRight aria-hidden />
            )}
          </Button>
          {details && (
            <ul id={detailsId} className="chat-pop-categories">
              {categories.map((category) => (
                <li key={category.name}>
                  <span className="chat-pop-truncate">{category.name}</span>
                  <span className="chat-mono">
                    {preciseTokens(category.tokens)}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </section>
  );
}

function WorkflowGuideGroup({
  guide,
  source,
}: {
  guide: ChatState["workflow_guide"];
  source: ChatState["workflow_guide_source"];
}) {
  const projectName =
    source?.kind === "project" ? source.project_name : guide?.project_name;
  return (
    <section aria-label="Workflow guide" className="chat-pop-guide">
      {guide ? (
        <>
          <div className="chat-pop-title">
            <span className="chat-pop-truncate">{guide.title}</span>
          </div>
          <small>
            {projectName
              ? `Workflow guide for ${projectName}, sent with the first message.`
              : "Workflow guide, sent with the first message."}
          </small>
          {guide.changed && (
            <small className="chat-pop-guide-note">
              The guide changed since. This Chat keeps the version it got; new
              Chats get the current one.
            </small>
          )}
        </>
      ) : source?.kind === "project_none" ? (
        <small>
          No workflow guide was sent (turned off for {source.project_name}).
        </small>
      ) : (
        <small>No workflow guide was active when this Chat started.</small>
      )}
    </section>
  );
}

function PlacesGroup({
  chat,
  guideAction,
}: {
  chat: ChatState;
  guideAction: ReactNode;
}) {
  const client = useChatClient();
  const { requestChat } = useChatRequests();
  const openProject = useContext(ProjectNavigation);
  const [failure, setFailure] = useState("");
  const [others, setOthers] = useState(false);
  const othersId = useId();
  const { folder } = chat;
  const count = folder.shared_with.length;
  if (folder.missing && count === 0 && !folder.project && !guideAction)
    return null;
  return (
    <PopoverFooter>
      {!folder.missing && (
        <PopoverFooterRow
          external
          onClick={() =>
            void client.openFolder(chat.id).then(
              () => setFailure(""),
              (reason: unknown) =>
                setFailure(failureText(reason, "open the folder")),
            )
          }
        >
          Open in {fileManagerName()}
        </PopoverFooterRow>
      )}
      {failure && (
        <small className="chat-pop-reveal-failure" role="alert">
          {failure}
        </small>
      )}
      {guideAction}
      {count > 0 && (
        <>
          <PopoverFooterRow
            aria-expanded={others}
            aria-controls={othersId}
            onClick={() => setOthers((open) => !open)}
          >
            {count} other {count === 1 ? "Chat" : "Chats"} here
          </PopoverFooterRow>
          {others && (
            <div id={othersId}>
              {folder.shared_with.map((other) => (
                <PopoverFooterRow
                  key={other.id}
                  onClick={() =>
                    requestChat({
                      kind: "open",
                      chatId: other.id,
                      retention: other.retention,
                    })
                  }
                >
                  <span className="chat-pop-truncate ms-3">{other.title}</span>
                </PopoverFooterRow>
              ))}
            </div>
          )}
        </>
      )}
      {folder.project &&
        (openProject ? (
          <PopoverFooterRow
            aria-label={`Open tickets of ${folder.project.title}`}
            onClick={() => folder.project && openProject(folder.project.id)}
          >
            <ProjectIcon project={folder.project} />
            <span className="chat-pop-truncate flex-1">
              {folder.project.title}
            </span>
            <span className="chat-pop-aside">Project</span>
          </PopoverFooterRow>
        ) : (
          <p className="chat-pop-line chat-pop-project">
            <ProjectIcon project={folder.project} />
            <span className="chat-pop-truncate">{folder.project.title}</span>
            <span className="chat-pop-aside">Project</span>
          </p>
        ))}
    </PopoverFooter>
  );
}

function LinkedRecordsGroup({
  chat,
  onFailure,
  onNavigate,
}: {
  chat: ChatState;
  onFailure?: ((failure: ChatFailureNotice | null) => void) | undefined;
  onNavigate?: (() => void) | undefined;
}) {
  const client = useChatClient();
  const statusLine = useStatusLine();
  const links = chat.links;
  const [all, setAll] = useState(false);
  const shown = firstLinks(orderedLinks(links), all);
  const settle = (name: string, action: () => Promise<void>): void =>
    void action().then(
      () => onFailure?.(null),
      (reason: unknown) =>
        onFailure?.(chatFailure(reason, name, () => settle(name, action))),
    );
  const remove = (record: (typeof links)[number]) =>
    settle(`remove the link to ${record.title}`, async () => {
      const link = { kind: record.kind, id: record.id };
      await client.removeLink(chat.id, link);
      // Undo links it again; the host's own relinking rules apply to it as to any link.
      statusLine.show({
        message: `Removed the link to ${record.kind === "ticket" ? record.reference : record.title}`,
        undo: () => client.addLink(chat.id, link),
      });
    });
  return (
    <div role="group" aria-label="Linked records" className="chat-pop-linked">
      <div className="chat-pop-linked-head">
        <span className="chat-pop-section-title">
          Linked records{links.length > 0 && ` (${links.length})`}
        </span>
        <LinkPicker
          linked={links}
          onPick={(record) =>
            settle(`link ${record.title}`, () =>
              client.addLink(chat.id, { kind: record.kind, id: record.id }),
            )
          }
        />
      </div>
      {links.length > 0 ? (
        <ul className="chat-pop-linked-list">
          {shown.map((record) => (
            <li key={`${record.kind}:${record.id}`}>
              <RecordChip
                record={record}
                backLabel={`Back to ${chat.title}`}
                chatTitle={chat.title}
                onNavigate={onNavigate}
                onRemove={() => remove(record)}
              />
            </li>
          ))}
          {links.length > 7 && (
            <li>
              <button
                type="button"
                className="rail-row-more"
                aria-expanded={all}
                onClick={() => setAll(!all)}
              >
                {all
                  ? "Show fewer"
                  : `Show ${links.length - shown.length} more`}
              </button>
            </li>
          )}
        </ul>
      ) : (
        <small>No linked records</small>
      )}
    </div>
  );
}

/** Both context entry points share the same panel and guide editor. */
function ContextPopover({
  chat,
  asOf,
  onFailure,
  children,
  returnTo,
  focusContext = false,
  align = "end",
}: {
  chat: ChatState;
  asOf?: string | undefined;
  onFailure?: ((failure: ChatFailureNotice | null) => void) | undefined;
  children: ReactNode;
  returnTo: RefObject<HTMLElement | null>;
  focusContext?: boolean;
  align?: "start" | "end";
}) {
  const group = useRef<HTMLElement | null>(null);
  const navigating = useRef(false);
  const guide = chat.workflow_guide;
  const [open, setOpen] = useState(false);
  const [editor, setEditor] = useState<Document | null>(null);
  const { openGuide, cancel, loading, failure } = useOpenChatGuide(
    (document) => {
      setEditor(document);
      setOpen(false);
    },
  );

  return (
    <>
      <Popover
        open={open}
        onOpenChange={(next) => {
          if (next) navigating.current = false;
          else cancel();
          setOpen(next);
        }}
      >
        {children}
        <PopoverContent
          align={align}
          aria-label="Chat context"
          variant="form-footer"
          className="w-75"
          tabIndex={-1}
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            if (focusContext) {
              group.current?.scrollIntoView?.({ block: "nearest" });
              group.current?.focus({ preventScroll: true });
            } else {
              // Focus the panel, so Copy does not look selected on open.
              (event.currentTarget as HTMLElement | null)?.focus();
            }
          }}
          onCloseAutoFocus={(event) => {
            if (editor || navigating.current) {
              navigating.current = false;
              event.preventDefault();
            } else if (focusContext && returnTo.current?.isConnected) {
              event.preventDefault();
              returnTo.current.focus();
            }
          }}
        >
          <div className="chat-pop">
            <FolderGroup chat={chat} />
            <HarnessGroup chat={chat} />
            <WorkflowGuideGroup
              guide={guide}
              source={chat.workflow_guide_source}
            />
            {chat.context && (
              <ContextGroup
                context={chat.context}
                asOf={asOf}
                groupRef={group}
              />
            )}
            {chat.retention !== "trashed" && (
              <LinkedRecordsGroup
                chat={chat}
                onFailure={onFailure}
                onNavigate={() => {
                  navigating.current = true;
                  setOpen(false);
                }}
              />
            )}
          </div>
          <PlacesGroup
            chat={chat}
            guideAction={
              guide?.available && (
                <>
                  <PopoverFooterRow
                    busy={loading}
                    onClick={() => void openGuide(guide.document_id)}
                  >
                    Open guide
                  </PopoverFooterRow>
                  {failure && (
                    <small className="chat-pop-reveal-failure" role="alert">
                      {failure}
                    </small>
                  )}
                </>
              )
            }
          />
        </PopoverContent>
      </Popover>
      {editor && (
        <ChatGuideEditor
          document={editor}
          onClose={() => setEditor(null)}
          resolveReturnFocus={() => returnTo.current}
        />
      )}
    </>
  );
}

/**
 * The header's one context button: the Project icon (else a folder) and the
 * folder's name, capped so it can never push into the title or the actions.
 * Everything else is in its popover.
 */
export function ChatContext({
  chat,
  asOf,
  onFailure,
  compact = false,
  inStrip = false,
  ticketShown,
}: {
  chat: ChatState;
  asOf?: string | undefined;
  onFailure?: (failure: ChatFailureNotice | null) => void;
  compact?: boolean | undefined;
  inStrip?: boolean;
  ticketShown?: string | undefined;
}) {
  const { folder, links } = chat;
  const trigger = useRef<HTMLButtonElement | null>(null);
  const additionalCount = links.length - 1;
  const primary = compact ? undefined : links[0];
  const extra = compact ? 0 : links.length - 1;
  const primaryText = primary
    ? primary.kind === "ticket"
      ? primary.reference
      : primary.title
    : null;
  const primaryWords = primary
    ? primary.kind === "ticket"
      ? `${primary.reference} ${primary.title}`
      : primary.title
    : null;
  const label = inStrip
    ? additionalCount > 0
      ? `${additionalCount} more linked ${additionalCount === 1 ? "record" : "records"}`
      : `Chat context · ${contextLabel(chat)}`
    : primaryWords
      ? `${primaryWords}${extra > 0 ? `, +${extra} more` : ""}, ${contextLabel(chat)}`
      : contextLabel(chat);
  const showCount =
    primary?.kind === "ticket" && primary.reference === ticketShown;
  const tip = primaryText ? `${primaryText} · ${folder.path}` : folder.path;

  return (
    <ContextPopover
      chat={chat}
      asOf={asOf}
      onFailure={onFailure}
      returnTo={trigger}
      align={inStrip ? "start" : "end"}
    >
      <Tooltip content={tip}>
        <PopoverTrigger asChild>
          <Button
            ref={trigger}
            variant="ghost"
            size="compact-caption"
            data-header-context={inStrip ? undefined : ""}
            data-context=""
            data-missing={folder.missing ? "" : undefined}
            aria-label={label}
          >
            {inStrip ? (
              additionalCount > 0 ? (
                `+${additionalCount}`
              ) : (
                "Context"
              )
            ) : showCount ? (
              extra > 0 && (
                <span className="chat-context-extra tabular-nums">
                  +{extra}
                </span>
              )
            ) : primary ? (
              <>
                {primary.kind === "ticket" ? (
                  <StatusIcon
                    status={primary.status}
                    own={primary.project_status}
                    decorative
                  />
                ) : primary.kind === "project" ? (
                  <ProjectIcon
                    project={{ id: primary.id, title: primary.title }}
                  />
                ) : primary.kind === "plan" ? (
                  <Layers size={14} aria-hidden />
                ) : (
                  <FileText size={14} aria-hidden />
                )}
                <span
                  className={
                    primary.kind === "ticket"
                      ? "font-mono chat-context-ref"
                      : "chat-context-name"
                  }
                >
                  {primaryText}
                </span>
                {extra > 0 && (
                  <span className="chat-context-extra tabular-nums">
                    +{extra}
                  </span>
                )}
              </>
            ) : (
              <>
                <FolderLead chat={chat} />
                <span className="chat-context-name">{folderLabel(folder)}</span>
              </>
            )}
            {!inStrip && <ChevronDown aria-hidden />}
          </Button>
        </PopoverTrigger>
      </Tooltip>
    </ContextPopover>
  );
}

/**
 * How full the context window is, hidden in the message box below 80% (Details
 * still shows it). From 80% it shows the share in a ring before Stop. It opens the same popover as the header, at its Context group, and
 * closing it returns to the message box.
 */
export function ContextCount({
  chat,
  context,
  asOf,
  returnTo,
}: {
  chat: ChatState;
  context: ContextUsage;
  asOf?: string | undefined;
  returnTo: RefObject<HTMLElement | null>;
}) {
  const words = contextWords(context);
  if (!words.full) return null;
  return (
    <ContextPopover chat={chat} asOf={asOf} returnTo={returnTo} focusContext>
      <PopoverTrigger asChild>
        <IconButton
          type="button"
          size="icon-compact"
          label={words.label}
          data-context-count=""
          tooltipSide="top"
          // The message box keeps focus while the popover opens.
          onMouseDown={(event) => event.preventDefault()}
        >
          <svg
            data-context-ring=""
            viewBox="0 0 16 16"
            fill="none"
            strokeWidth={2}
            aria-hidden
          >
            <circle cx={8} cy={8} r={6} />
            <circle
              cx={8}
              cy={8}
              r={6}
              pathLength={100}
              strokeDasharray={`${words.percent} 100`}
              transform="rotate(-90 8 8)"
            />
          </svg>
        </IconButton>
      </PopoverTrigger>
      {/* Said once when the window passes 80%. */}
      <span className="sr-only" role="status">
        {`Context window ${words.percent}% full`}
      </span>
    </ContextPopover>
  );
}
