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
  Folder,
  FolderX,
  GitBranch,
} from "lucide-react";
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
import { fileManagerName } from "@/lib/platform";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { FolderRows } from "@/features/chats/chat-menus";
import { useChatMenuActions } from "@/features/chats/chat-menu-actions";
import { PathText } from "@/components/ui/path-text";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import {
  useChatClient,
  type ChatClient,
  type ChatState,
  type ContextUsage,
  type HarnessStatus,
} from "@/features/chats/client";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useChatFeature } from "@/features/chats/use-chats";
import { ProjectNavigation } from "@/features/documents/navigation";
import type { Document } from "@/features/documents/api";
import { ChatGuideEditor } from "@/features/chats/ChatGuideEditor";
import { useOpenChatGuide } from "@/features/chats/use-open-chat-guide";
import { contextLabel, folderLabel } from "@/features/chats/model";
import {
  clockTime,
  contextWords,
  preciseTokens,
  tokens,
} from "@/features/chats/reports";

/** A check that has not answered by then reads as "Couldn't check". */
const CHECK_TIMEOUT_MS = 8_000;

/**
 * The last answer per harness, per client: reopening the popover shows it while
 * the check runs again, instead of "Checking…" every time.
 */
const lastChecks = new WeakMap<ChatClient, Map<string, HarnessStatus | null>>();
function checksOf(client: ChatClient) {
  let checks = lastChecks.get(client);
  if (!checks) {
    checks = new Map();
    lastChecks.set(client, checks);
  }
  return checks;
}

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
  const { folder } = chat;
  const branch = folder.branch;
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
        <div className="chat-pop-title">
          <span className="chat-pop-truncate">{folderLabel(folder)}</span>
          <IconButton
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
  const client = useChatClient();
  const id = chat.harness.id;
  const known = checksOf(client);
  // undefined: no answer yet; null: the check failed or never answered.
  const [status, setStatus] = useState<HarnessStatus | null | undefined>(() =>
    known.get(id),
  );
  const [checks, setChecks] = useState(0);
  const [checking, setChecking] = useState(true);
  useEffect(() => {
    let current = true;
    const answer = (found: HarnessStatus | null) => {
      if (!current) return;
      known.set(id, found);
      setStatus(found);
      setChecking(false);
    };
    const timer = setTimeout(() => answer(null), CHECK_TIMEOUT_MS);
    client.harnesses().then(
      (found) => {
        clearTimeout(timer);
        answer(found.find((item) => item.id === id) ?? null);
      },
      // A check that failed says nothing about the sign-in: not "Signed in".
      () => {
        clearTimeout(timer);
        answer(null);
      },
    );
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [client, known, id, checks]);
  const word = status?.word;
  const ready = status != null && !word;
  const version = status?.version;
  const executable = status?.path;
  return (
    <section aria-label="Harness">
      <div className="chat-pop-harness">
        <span className="chat-pop-line">
          <HarnessMark harness={id} name={chat.harness.name} decorative />
          <span className="chat-pop-truncate">{chat.harness.name}</span>
        </span>
        <span className="chat-pop-status" role="status">
          {/* Opening shows the last answer while it checks again; asking
              to check again says it is checking. */}
          {status === undefined || (checking && checks > 0) ? (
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
      {!ready && status !== undefined && (
        <Button
          variant="ghost"
          size="xs"
          data-recheck=""
          disabled={checking}
          onClick={() => {
            setChecking(true);
            setChecks((count) => count + 1);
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
      <small className="chat-pop-context-note">
        {words.full && <StatusDot tone="attention" size={6} />}
        {note}
      </small>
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
  const { requestChat } = useChatFeature();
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

/** Both context entry points share the same panel and guide editor. */
function ContextPopover({
  chat,
  asOf,
  children,
  returnTo,
  focusContext = false,
}: {
  chat: ChatState;
  asOf?: string | undefined;
  children: ReactNode;
  returnTo: RefObject<HTMLElement | null>;
  focusContext?: boolean;
}) {
  const group = useRef<HTMLElement | null>(null);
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
          if (!next) cancel();
          setOpen(next);
        }}
      >
        {children}
        <PopoverContent
          align="end"
          aria-label="Chat context"
          variant="form-footer"
          className="w-70"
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
            if (editor) {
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
}: {
  chat: ChatState;
  asOf?: string | undefined;
}) {
  const { folder } = chat;
  const trigger = useRef<HTMLButtonElement | null>(null);
  return (
    <ContextPopover chat={chat} asOf={asOf} returnTo={trigger}>
      <Tooltip content={folder.path}>
        <PopoverTrigger asChild>
          <Button
            ref={trigger}
            variant="ghost"
            size="sm"
            data-context=""
            data-missing={folder.missing ? "" : undefined}
            aria-label={contextLabel(chat)}
          >
            <FolderLead chat={chat} />
            <span className="chat-context-name">{folderLabel(folder)}</span>
            <ChevronDown aria-hidden />
          </Button>
        </PopoverTrigger>
      </Tooltip>
    </ContextPopover>
  );
}

/**
 * How full the context window is, as a quiet count before Stop ("144k"); from
 * 80% it says the share with the attention dot. It opens the same popover as
 * the header, at its Context group, and closing it returns to the message box.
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
  return (
    <ContextPopover chat={chat} asOf={asOf} returnTo={returnTo} focusContext>
      <PopoverTrigger asChild>
        <Button
          variant="ghost"
          size="xs"
          data-context-count=""
          data-full={words.full ? "" : undefined}
          aria-label={words.label}
          // The message box keeps focus while the popover opens.
          onMouseDown={(event) => event.preventDefault()}
        >
          {words.full ? (
            <>
              <StatusDot tone="attention" size={6} />
              {words.percent}% context
            </>
          ) : (
            tokens(context.used)
          )}
        </Button>
      </PopoverTrigger>
      {/* Said once when the window passes 80%. */}
      <span className="sr-only" role="status">
        {words.full ? `Context window ${words.percent}% full` : ""}
      </span>
    </ContextPopover>
  );
}
