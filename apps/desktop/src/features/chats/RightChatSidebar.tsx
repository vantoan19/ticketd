import {
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react";
import {
  ChevronDown,
  ChevronRight,
  File,
  FileDiff,
  FileText,
  Folder,
  FolderX,
  GitBranch,
  Image,
  Layers,
  X,
} from "lucide-react";
import { IconButton } from "@/components/ui/icon-button";
import { PathText } from "@/components/ui/path-text";
import { Sheet, SheetContent, SheetTitle } from "@/components/ui/sheet";
import { Tooltip } from "@/components/ui/tooltip";
import { useCopy } from "@/components/ui/use-copy";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import { cardWorkspace } from "@/features/attachments/card-preview";
import {
  ChatArtifactInspector,
  type BesideTicketProps,
  type InspectorComposerBridge,
} from "@/features/chats/ChatArtifactInspector";
import { ChatGuideEditor } from "@/features/chats/ChatGuideEditor";
import { useOpenChatGuide } from "@/features/chats/use-open-chat-guide";
import { ATTACHMENT_LINK_PREFIX } from "@/features/markdown/attachment-order";
import {
  isArchivedProjectRecord,
  type ChatSnapshot,
  type LinkedRecord,
} from "@/features/chats/client";
import { folderLabel } from "@/features/chats/model";
import {
  fileCounts,
  fileKind,
  fileLabel,
  runningPlan,
  tokens,
} from "@/features/chats/reports";
import {
  SubAgentTree,
  type AgentTreeState,
} from "@/features/chats/SubAgentTree";
import { PlanSteps } from "@/features/chats/TurnReports";
import type { AgentBranch } from "@/features/chats/sub-agents";
import type { Document } from "@/features/documents/api";
import {
  DocumentNavigation,
  PlanNavigation,
  ProjectNavigation,
} from "@/features/documents/navigation";
import { PlanSplitBar } from "@/features/plans/PlanProgress";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import { BesideTicket, TicketNavigation } from "@/features/tickets/navigation";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import {
  focusChatFilePreview,
  type ChatFileTabStore,
  type ChatFileTarget,
  type OpenChatFile,
} from "./chat-file-tabs";
import { conversationFiles } from "./files";

function RailRecordRow({
  record,
  beside,
  backLabel,
  beforeOpenTicket,
}: {
  record: LinkedRecord;
  beside: string | null;
  backLabel: string;
  beforeOpenTicket: (reference: string) => void;
}) {
  const openTicket = useContext(TicketNavigation);
  const openDocument = useContext(DocumentNavigation);
  const openPlan = useContext(PlanNavigation);
  const openProject = useContext(ProjectNavigation);
  const icon =
    record.kind === "ticket" ? (
      <StatusIcon status={record.status} size={14} decorative />
    ) : record.kind === "project" ? (
      <ProjectIcon project={record} />
    ) : record.kind === "plan" ? (
      <Layers size={14} aria-hidden />
    ) : (
      <FileText size={14} aria-hidden />
    );
  const rightMeta =
    record.kind === "ticket"
      ? record.reference
      : record.kind === "project"
        ? "Project"
        : record.kind === "plan"
          ? "Plan"
          : "Document";
  const name =
    record.kind === "ticket"
      ? `${record.reference} ${record.title}`
      : record.kind === "project"
        ? `the Project ${record.title}`
        : record.kind === "plan"
          ? `the Plan ${record.title}`
          : `the Document ${record.title}`;
  if (
    record.kind === "project" &&
    (!openProject || isArchivedProjectRecord(record))
  ) {
    return (
      <div className="rail-row" data-static="">
        <span className="rail-row-icon" aria-hidden="true">
          {icon}
        </span>
        <span className="rail-row-label truncate">{record.title}</span>
        <span className="rail-row-meta">{rightMeta}</span>
      </div>
    );
  }
  return (
    <button
      type="button"
      className="rail-row"
      aria-label={`Open ${name}`}
      data-chat-ticket-link={
        record.kind === "ticket" ? record.reference : undefined
      }
      aria-current={
        record.kind === "ticket" && record.reference === beside
          ? "true"
          : undefined
      }
      onClick={() => {
        switch (record.kind) {
          case "ticket":
            if (openTicket) beforeOpenTicket(record.reference);
            openTicket?.(record.reference);
            return;
          case "project":
            openProject?.(record.id);
            return;
          case "plan":
            openPlan?.(record.id);
            return;
          case "document":
            openDocument?.(record.id, backLabel);
            return;
        }
      }}
    >
      <span className="rail-row-icon" aria-hidden="true">
        {icon}
      </span>
      <span className="rail-row-label truncate">{record.title}</span>
      <span
        className="rail-row-meta"
        data-mono={record.kind === "ticket" ? "" : undefined}
      >
        {rightMeta}
      </span>
    </button>
  );
}

export function RightChatSidebar({
  id,
  snapshot,
  branches,
  selected,
  select,
  close,
  open,
  beside,
  inspecting,
  openedFromDetails,
  compact,
  maximized,
  drawerHost,
  returnFocus,
  tabStore,
  besideTicket,
  composerBridgeRef,
  onOpenFile,
  onPreview,
  onBackToDetails,
  onToggleMaximize,
  onCloseInspector,
  onReturnFileFocus,
}: {
  id: string;
  snapshot: ChatSnapshot;
  branches: AgentBranch[];
  selected: string | null;
  select: (id: string | null) => void;
  close: () => void;
  open: boolean;
  beside: boolean;
  inspecting: boolean;
  openedFromDetails: boolean;
  compact: boolean;
  maximized: boolean;
  drawerHost: HTMLDivElement | null;
  returnFocus: RefObject<HTMLButtonElement | null>;
  tabStore: ChatFileTabStore;
  besideTicket?: BesideTicketProps | undefined;
  composerBridgeRef?: RefObject<InspectorComposerBridge | null> | undefined;
  onOpenFile: (path: string) => Promise<void>;
  onPreview: OpenChatFile;
  onBackToDetails: () => void;
  onToggleMaximize: () => void;
  onCloseInspector: () => void;
  onReturnFileFocus: () => boolean;
}) {
  const { chat, items } = snapshot;
  const [tree, setTree] = useState<AgentTreeState>(() => ({
    filter: "all",
    showEarlier: false,
    expanded: new Map(),
    earlierTasks: new Set(),
  }));
  const { files, attachments, images, links } = useMemo(
    () => conversationFiles(items),
    [items],
  );
  const [workspace, setWorkspace] = useState<string>();
  const needsWorkspace = !!(images.length && links.length);
  useEffect(() => {
    if (!needsWorkspace) return;
    let shown = true;
    void cardWorkspace().then(
      (workspaceId) => {
        if (shown) setWorkspace(workspaceId);
      },
      () => {},
    );
    return () => {
      shown = false;
    };
  }, [needsWorkspace]);
  const knownImages = new Set(
    images.map((file) => `${ATTACHMENT_LINK_PREFIX}${workspace}/${file.id}`),
  );
  const linkedFiles = links.filter(
    ([key]) => !workspace || !knownImages.has(key),
  );
  const fileCount =
    files.length + attachments.length + images.length + linkedFiles.length;
  const previewFromDrawer = useRef(false);
  const openPreview = (file: ChatFileTarget, opener?: HTMLElement) => {
    previewFromDrawer.current = drawerHost !== null;
    onPreview(file, opener);
  };
  const hasActivity = !!(branches.length || chat.background_tasks.length);
  const plan = runningPlan(items);
  const hasPlan = !!plan?.steps.length;
  const hasContext = !!(
    chat.folder.path ||
    chat.links.length ||
    chat.context ||
    chat.workflow_guide
  );
  const [filesOpen, setFilesOpen] = useState(true);
  const [planOpen, setPlanOpen] = useState<boolean | null>(null);
  const isPlanOpen = planOpen ?? fileCount === 0;
  const [contextOpen, setContextOpen] = useState(true);
  const filesListId = useId();
  const planStepsId = useId();
  const contextBodyId = useId();
  const besideRef = useContext(BesideTicket);
  const { copied, copy } = useCopy();
  const guideButton = useRef<HTMLButtonElement>(null);
  const [guideEditor, setGuideEditor] = useState<Document | null>(null);
  const guide = useOpenChatGuide(setGuideEditor);
  const contextLinks = useRef<HTMLDivElement>(null);
  const drawerTitle = useRef<HTMLHeadingElement>(null);
  const ticketOpener = useRef<{ reference: string; beside: boolean } | null>(
    null,
  );
  const restoreTicketLink = useCallback(() => {
    const opener = ticketOpener.current;
    ticketOpener.current = null;
    if (!opener?.beside) return false;
    const chip = [
      ...(contextLinks.current?.querySelectorAll<HTMLButtonElement>(
        "[data-chat-ticket-link]",
      ) ?? []),
    ].find((element) => element.dataset.chatTicketLink === opener.reference);
    if (!chip || chip.closest('[hidden], [inert], [aria-hidden="true"]'))
      return false;
    chip.focus({ preventScroll: true });
    return true;
  }, []);
  const closedFromInspecting = useRef(false);
  useLayoutEffect(() => {
    const opener = ticketOpener.current;
    if (!opener) return;
    if (beside) {
      opener.beside = true;
      return;
    }
    if (!opener.beside || !open || inspecting) return;
    if (drawerHost) {
      // Drawer stays open when stepping back from Ticket to Chat details.
      const frame = window.requestAnimationFrame(() => {
        if (!ticketOpener.current?.beside) return;
        if (!restoreTicketLink()) drawerTitle.current?.focus();
      });
      return () => window.cancelAnimationFrame(frame);
    }
    // The ticket changes the Chat width. Wait for the restored rail to take
    // its place after the workspace restores its own focus.
    const frame = window.requestAnimationFrame(() => {
      if (!ticketOpener.current?.beside || restoreTicketLink()) return;
      returnFocus.current
        ?.closest(".chat-layout")
        ?.querySelector<HTMLElement>("#chat-heading")
        ?.focus({ preventScroll: true });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [beside, drawerHost, inspecting, open, restoreTicketLink, returnFocus]);
  const planCounts = useMemo(() => {
    if (!plan) return null;
    const completed = plan.steps.filter(
      (step) => step.status === "completed",
    ).length;
    const inProgress = plan.steps.filter(
      (step) => step.status === "in_progress",
    ).length;
    const pending = plan.steps.length - completed - inProgress;
    return {
      completed,
      total: plan.steps.length,
      bar: {
        todo: pending,
        in_progress: inProgress,
        in_review: 0,
        done: completed,
        canceled: 0,
        duplicate: 0,
      },
    };
  }, [plan]);
  const detailsContent = (
    <div className="rail-details-view" hidden={inspecting}>
      <div className="detail-header">
        {drawerHost && !inspecting ? (
          <SheetTitle ref={drawerTitle} tabIndex={-1}>
            Chat details
          </SheetTitle>
        ) : (
          <h2 className="font-medium">Chat details</h2>
        )}
        <IconButton label="Hide Chat details" onClick={close}>
          <X aria-hidden />
        </IconButton>
      </div>
      <div className="rail-scroll" data-chat-rail="">
        {hasActivity && (
          <SubAgentTree
            chat={chat}
            branches={branches}
            selected={selected}
            select={select}
            openFile={openPreview}
            state={tree}
            setState={setTree}
          />
        )}
        {fileCount > 0 && (
          <section className="rail-section" aria-label="Files">
            <div className="rail-section-head">
              <button
                type="button"
                className="rail-section-toggle"
                aria-expanded={filesOpen}
                aria-controls={filesListId}
                onClick={() => setFilesOpen((current) => !current)}
              >
                <span>Files</span>
                {filesOpen ? (
                  <ChevronDown size={14} aria-hidden />
                ) : (
                  <ChevronRight size={14} aria-hidden />
                )}
              </button>
              <span className="rail-section-meta">{fileCount}</span>
            </div>
            {filesOpen && (
              <ul id={filesListId} className="rail-list">
                {files.map(({ file, reportId }) => {
                  const counts =
                    file.added_lines != null && file.removed_lines != null
                      ? fileCounts(file)
                      : fileKind(file);
                  return (
                    <li key={file.open_path}>
                      <Tooltip content={file.path}>
                        <button
                          type="button"
                          className="rail-row"
                          aria-label={fileLabel(file, true)}
                          onClick={(event) => {
                            if (openPreview) {
                              openPreview(
                                {
                                  kind: "diff",
                                  path: file.open_path,
                                  title: file.path,
                                  toolId: reportId,
                                },
                                event.currentTarget,
                              );
                              return;
                            }
                            void onOpenFile(file.open_path);
                          }}
                        >
                          <span className="rail-row-icon" aria-hidden="true">
                            <FileDiff aria-hidden />
                          </span>
                          <span className="rail-row-label truncate">
                            <PathText path={file.path} />
                          </span>
                          {!file.confirmed ? (
                            <span className="rail-row-meta">Not confirmed</span>
                          ) : (
                            counts && (
                              <span className="rail-row-meta" data-mono="">
                                {counts}
                              </span>
                            )
                          )}
                        </button>
                      </Tooltip>
                    </li>
                  );
                })}
                {attachments.map((file) => (
                  <li key={file.id}>
                    <button
                      type="button"
                      className="rail-row"
                      onClick={(event) =>
                        openPreview(
                          { kind: "sent", title: file.name, file },
                          event.currentTarget,
                        )
                      }
                    >
                      <span className="rail-row-icon" aria-hidden="true">
                        <File aria-hidden />
                      </span>
                      <span className="rail-row-label truncate">
                        {file.name}
                      </span>
                    </button>
                  </li>
                ))}
                {images.map((file) => (
                  <li key={file.id}>
                    <button
                      type="button"
                      className="rail-row"
                      onClick={(event) =>
                        openPreview(
                          {
                            kind: "attachment",
                            title: file.display_name,
                            target: { id: file.id, initial: file },
                          },
                          event.currentTarget,
                        )
                      }
                    >
                      <span className="rail-row-icon" aria-hidden="true">
                        <Image aria-hidden />
                      </span>
                      <span className="rail-row-label truncate">
                        {file.display_name}
                      </span>
                    </button>
                  </li>
                ))}
                {linkedFiles.map(([key, file]) => (
                  <li key={key}>
                    <button
                      type="button"
                      className="rail-row"
                      onClick={(event) =>
                        openPreview(file, event.currentTarget)
                      }
                    >
                      <span className="rail-row-icon" aria-hidden="true">
                        {file.kind === "image" ? (
                          <Image aria-hidden />
                        ) : (
                          <File aria-hidden />
                        )}
                      </span>
                      <span className="rail-row-label truncate">
                        {file.title}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </section>
        )}
        {plan && hasPlan && planCounts && (
          <section className="rail-section" aria-label="Plan">
            <div className="rail-section-head">
              <button
                type="button"
                className="rail-section-toggle"
                aria-expanded={isPlanOpen}
                aria-controls={planStepsId}
                onClick={() => setPlanOpen(!isPlanOpen)}
              >
                <span>Plan</span>
                {isPlanOpen ? (
                  <ChevronDown size={14} aria-hidden />
                ) : (
                  <ChevronRight size={14} aria-hidden />
                )}
              </button>
              <span className="rail-section-meta">
                {planCounts.completed}/{planCounts.total}
              </span>
            </div>
            <PlanSplitBar
              name="Plan progress"
              counts={planCounts.bar}
              decorative
              className="rail-plan-bar"
            />
            {isPlanOpen && (
              <div id={planStepsId} className="rail-plan-steps">
                <PlanSteps steps={plan.steps} />
              </div>
            )}
          </section>
        )}
        {hasContext && (
          <section className="rail-section" aria-label="Context">
            <div className="rail-section-head">
              <button
                type="button"
                className="rail-section-toggle"
                aria-expanded={contextOpen}
                aria-controls={contextBodyId}
                onClick={() => setContextOpen((current) => !current)}
              >
                <span>Context</span>
                {contextOpen ? (
                  <ChevronDown size={14} aria-hidden />
                ) : (
                  <ChevronRight size={14} aria-hidden />
                )}
              </button>
              {chat.context && (
                <span className="rail-section-meta">
                  {tokens(chat.context.used)} / {tokens(chat.context.window)}
                </span>
              )}
            </div>
            {contextOpen && (
              <div id={contextBodyId} className="rail-list">
                {(chat.folder.path || chat.folder.name) && (
                  <Tooltip content={chat.folder.path}>
                    <button
                      type="button"
                      className="rail-row"
                      aria-label={`${folderLabel(chat.folder)}, ${chat.folder.managed ? "Managed" : chat.folder.missing ? "Missing" : "Local"}, copy path`}
                      onClick={() => void copy("Path", chat.folder.path)}
                    >
                      <span className="rail-row-icon" aria-hidden="true">
                        {chat.folder.missing ? (
                          <FolderX aria-hidden />
                        ) : chat.folder.project ? (
                          <ProjectIcon project={chat.folder.project} />
                        ) : (
                          <Folder aria-hidden />
                        )}
                      </span>
                      <span className="rail-row-label truncate">
                        {folderLabel(chat.folder)}
                      </span>
                      <span className="rail-row-meta">
                        {copied
                          ? "Copied"
                          : chat.folder.managed
                            ? "Managed"
                            : chat.folder.missing
                              ? "Missing"
                              : "Local"}
                      </span>
                    </button>
                  </Tooltip>
                )}
                {chat.folder.branch?.name && (
                  <div className="rail-row" data-static="">
                    <span className="rail-row-icon" aria-hidden="true">
                      <GitBranch aria-hidden />
                    </span>
                    <span className="rail-row-label truncate">
                      <bdo dir="ltr">{chat.folder.branch.name}</bdo>
                    </span>
                    {chat.folder.branch.kind === "detached" && (
                      <span className="rail-row-meta">Detached</span>
                    )}
                  </div>
                )}
                {!!chat.links.length && (
                  <div
                    ref={contextLinks}
                    role="group"
                    aria-label="Linked records"
                    className="rail-list"
                  >
                    {chat.links.map((record) => (
                      <RailRecordRow
                        key={`${record.kind}:${record.id}`}
                        record={record}
                        beside={besideRef}
                        backLabel={`Back to ${chat.title}`}
                        beforeOpenTicket={(reference) => {
                          ticketOpener.current = { reference, beside: false };
                        }}
                      />
                    ))}
                  </div>
                )}
                {chat.workflow_guide && (
                  <>
                    <button
                      ref={guideButton}
                      type="button"
                      className="rail-row"
                      aria-label={`Instructions, ${chat.workflow_guide.title || "AGENTS.md"}`}
                      disabled={!chat.workflow_guide.available || guide.loading}
                      onClick={() => {
                        if (chat.workflow_guide?.available) {
                          void guide.openGuide(chat.workflow_guide.document_id);
                        }
                      }}
                    >
                      <span className="rail-row-icon" aria-hidden="true">
                        <FileText aria-hidden />
                      </span>
                      <span className="rail-row-label truncate">
                        Instructions
                      </span>
                      <span className="rail-row-meta" data-mono="">
                        {chat.workflow_guide.title || "AGENTS.md"}
                      </span>
                    </button>
                    {guide.failure && (
                      <p role="alert" className="rail-tree-failure">
                        {guide.failure}
                      </p>
                    )}
                  </>
                )}
              </div>
            )}
          </section>
        )}
      </div>
      {guideEditor && (
        <ChatGuideEditor
          document={guideEditor}
          onClose={() => setGuideEditor(null)}
          resolveReturnFocus={() => guideButton.current}
        />
      )}
    </div>
  );
  const content = (
    <>
      {(!inspecting || openedFromDetails) && detailsContent}
      {inspecting && (
        <>
          {drawerHost && (
            <SheetTitle className="sr-only">Artifact inspector</SheetTitle>
          )}
          <ChatArtifactInspector
            snapshot={snapshot}
            store={tabStore}
            besideTicket={besideTicket}
            compact={compact}
            maximized={maximized}
            composerBridgeRef={composerBridgeRef}
            onBackToDetails={onBackToDetails}
            onToggleMaximize={onToggleMaximize}
            onClose={onCloseInspector}
          />
        </>
      )}
    </>
  );
  return drawerHost ? (
    <Sheet
      open={open}
      onOpenChange={(next) => {
        if (!next) {
          closedFromInspecting.current = inspecting;
          if (inspecting) onCloseInspector();
          else close();
        }
      }}
    >
      <SheetContent
        id={id}
        container={drawerHost}
        data-chat-sidebar="drawer"
        data-mode={inspecting ? "inspector" : "details"}
        showCloseButton={false}
        returnFocus={returnFocus}
        onEscapeKeyDown={(event) => {
          if (
            event.defaultPrevented ||
            (event.target instanceof HTMLElement &&
              event.target.closest("[data-view-field], [data-find-input]"))
          ) {
            event.preventDefault();
            return;
          }
          if (inspecting && openedFromDetails) {
            event.preventDefault();
            onBackToDetails();
          }
        }}
        onOpenAutoFocus={(event) => {
          if (inspecting) {
            const preview = document
              .getElementById(id)
              ?.querySelector<HTMLElement>("[data-chat-file-preview]");
            if (preview) {
              event.preventDefault();
              focusChatFilePreview(preview);
              return;
            }
          }
          if (!ticketOpener.current?.beside) return;
          event.preventDefault();
          if (!restoreTicketLink()) drawerTitle.current?.focus();
        }}
        onCloseAutoFocus={(event) => {
          if (closedFromInspecting.current) {
            closedFromInspecting.current = false;
            if (onReturnFileFocus()) {
              event.preventDefault();
              return;
            }
          }
          if (!previewFromDrawer.current) return;
          previewFromDrawer.current = false;
          const preview = returnFocus.current
            ?.closest(".chat-layout")
            ?.querySelector<HTMLElement>("[data-chat-file-preview]");
          if (!preview) return;
          if (document.activeElement !== preview && preserveNewerFocus(event)) {
            return;
          }
          event.preventDefault();
          focusChatFilePreview(preview);
        }}
        aria-describedby={undefined}
      >
        {content}
      </SheetContent>
    </Sheet>
  ) : open ? (
    <aside
      id={id}
      data-chat-sidebar="rail"
      data-mode={inspecting ? "inspector" : "details"}
      aria-label={inspecting ? "Artifact inspector" : "Chat details"}
    >
      {content}
    </aside>
  ) : null;
}
