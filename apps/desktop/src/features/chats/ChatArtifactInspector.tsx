import {
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type RefObject,
} from "react";
import { ArrowLeft, Maximize2, Minimize2, X } from "lucide-react";
import { Tabs } from "radix-ui";
import { IconButton } from "@/components/ui/icon-button";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { Tooltip } from "@/components/ui/tooltip";
import { ChatTicketPane } from "@/features/chats/ChatTicketPane";
import { ChatFileStage } from "@/features/chats/ChatFileStage";
import { ContextCount } from "@/features/chats/ChatContext";
import { Composer } from "@/features/chats/Composer";
import type { ComposerMentions } from "@/features/chats/ComposerField";
import { ComposerControls } from "@/features/chats/ComposerControls";
import { shownOf, useCodexCommands } from "@/features/chats/composer-settings";
import { conversationFiles } from "@/features/chats/files";
import {
  focusChatFilePreview,
  type ChatFileTab,
  type ChatFileTabStore,
  type ChatFileTarget,
} from "@/features/chats/chat-file-tabs";
import type { ChatAttachmentInput } from "@/features/chats/composer-attachments";
import {
  useChatClient,
  type ChatSnapshot,
  type LinkRef,
} from "@/features/chats/client";
import type { SaveResult } from "@/features/chats/drafts";
import { draftOf } from "@/features/chats/drafts";
import { liveTasks } from "@/features/chats/background-tasks";
import {
  composerControls,
  composerPlaceholder,
  isLive,
  stopWords,
  turnRuns,
} from "@/features/chats/model";
import { lastAsk } from "@/features/chats/reports";
import { InspectingChatId } from "@/features/tickets/navigation";
import type { Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";

export type BesideTicketProps = {
  reference: string;
  projects: readonly Project[];
  plans: Plan[];
  onSelect: (reference: string) => void;
  onExpand: () => void;
  onClose: () => void;
};

export type InspectorComposerBridge = {
  onSend: (
    text: string,
    links: LinkRef[],
    attachments?: ChatAttachmentInput[],
  ) => Promise<SaveResult>;
  onQueue: (
    text: string,
    links: LinkRef[],
    attachments?: ChatAttachmentInput[],
  ) => Promise<SaveResult>;
  onStop?: (() => void) | undefined;
  onChangeSetting: (
    setting: "model" | "effort" | "permission",
    value: string,
  ) => void;
};

type InspectMode = "changes" | "preview" | "ticket" | "tasklog";

function modeOfTab(
  tab: ChatFileTab | null,
): Exclude<InspectMode, "ticket"> | null {
  if (!tab) return null;
  if (tab.kind === "diff") return "changes";
  if (tab.kind === "background-task" || tab.kind === "output") return "tasklog";
  return "preview";
}

function basename(path: string) {
  return path.split(/[/\\]/).at(-1) || path;
}

export function ChatArtifactInspector({
  snapshot,
  store,
  besideTicket,
  compact,
  maximized,
  composerBridgeRef,
  onBackToDetails,
  onToggleMaximize,
  onClose,
}: {
  snapshot: ChatSnapshot;
  store: ChatFileTabStore;
  besideTicket?: BesideTicketProps | undefined;
  compact: boolean;
  maximized: boolean;
  composerBridgeRef?: RefObject<InspectorComposerBridge | null> | undefined;
  onBackToDetails: () => void;
  onToggleMaximize: () => void;
  onClose: () => void;
}) {
  const client = useChatClient();
  const { chat, items } = snapshot;
  const { open: openTabs, active } = useSyncExternalStore(
    store.subscribe,
    store.snapshot,
  );
  const activeTab = useMemo(
    () =>
      active ? (openTabs.find((tab) => tab.key === active) ?? null) : null,
    [active, openTabs],
  );
  const { files, attachments, images, links } = useMemo(
    () => conversationFiles(items),
    [items],
  );
  const changeCandidates = useMemo(() => {
    const entries: {
      key: string;
      label: string;
      full: string;
      target: ChatFileTarget;
    }[] = files.map(({ file, reportId }) => ({
      key: file.open_path,
      label: basename(file.path),
      full: file.path,
      target: {
        kind: "diff",
        path: file.open_path,
        title: file.path,
        toolId: reportId,
      },
    }));
    if (
      activeTab?.kind === "diff" &&
      !entries.some((entry) => entry.key === activeTab.path)
    ) {
      entries.push({
        key: activeTab.path,
        label: basename(activeTab.title),
        full: activeTab.title,
        target: activeTab,
      });
    }
    return entries;
  }, [activeTab, files]);
  const previewCandidates = useMemo(() => {
    const entries: {
      key: string;
      label: string;
      full: string;
      target: ChatFileTarget;
    }[] = [
      ...attachments.map((file) => ({
        key: `sent:${file.id}`,
        label: file.name,
        full: file.name,
        target: { kind: "sent" as const, title: file.name, file },
      })),
      ...images.map((file) => ({
        key: `att:${file.id}`,
        label: file.display_name,
        full: file.display_name,
        target: {
          kind: "attachment" as const,
          title: file.display_name,
          target: { id: file.id, initial: file },
        },
      })),
      ...links.map(([url, target]) => ({
        key: `link:${url}`,
        label: target.title,
        full: target.title,
        target,
      })),
    ];
    if (
      activeTab &&
      modeOfTab(activeTab) === "preview" &&
      !entries.some(
        (entry) =>
          (entry.target.kind === activeTab.kind &&
            entry.label === activeTab.title) ||
          (activeTab.kind === "sent" &&
            entry.key === `sent:${activeTab.file.id}`),
      )
    ) {
      entries.push({
        key: activeTab.key,
        label: activeTab.title,
        full: activeTab.title,
        target: activeTab,
      });
    }
    return entries;
  }, [activeTab, attachments, images, links]);
  const taskCandidates = useMemo(() => {
    const entries: { key: string; label: string; target: ChatFileTarget }[] =
      chat.background_tasks.map((task) => ({
        key: task.id,
        label: task.title,
        target: {
          kind: "background-task",
          taskId: task.id,
          title: task.title,
        },
      }));
    if (
      activeTab &&
      modeOfTab(activeTab) === "tasklog" &&
      activeTab.kind === "output"
    ) {
      entries.push({
        key: activeTab.key,
        label: activeTab.title,
        target: activeTab,
      });
    }
    return entries;
  }, [activeTab, chat.background_tasks]);

  const tabMode = modeOfTab(activeTab);
  const ticketRef = besideTicket?.reference ?? null;
  const [trackedTabKey, setTrackedTabKey] = useState<string | null>(
    activeTab?.key ?? null,
  );
  const [trackedTicketRef, setTrackedTicketRef] = useState<string | null>(
    ticketRef,
  );
  const [selectedMode, setSelectedMode] = useState<InspectMode | null>(() =>
    ticketRef && !tabMode ? "ticket" : tabMode,
  );
  if (trackedTabKey !== (activeTab?.key ?? null)) {
    setTrackedTabKey(activeTab?.key ?? null);
    if (tabMode) setSelectedMode(tabMode);
    else if (ticketRef) setSelectedMode("ticket");
  }
  if (trackedTicketRef !== ticketRef) {
    setTrackedTicketRef(ticketRef);
    if (ticketRef) setSelectedMode("ticket");
    else if (tabMode) setSelectedMode(tabMode);
  }

  const availableModes = useMemo(() => {
    const modes: { id: InspectMode; label: string }[] = [];
    if (changeCandidates.length > 0 || tabMode === "changes") {
      modes.push({ id: "changes", label: "Changes" });
    }
    if (previewCandidates.length > 0 || tabMode === "preview") {
      modes.push({ id: "preview", label: "Preview" });
    }
    if (besideTicket) {
      modes.push({ id: "ticket", label: besideTicket.reference });
    }
    if (taskCandidates.length > 0 || tabMode === "tasklog") {
      modes.push({ id: "tasklog", label: "Task log" });
    }
    return modes;
  }, [
    besideTicket,
    changeCandidates.length,
    previewCandidates.length,
    tabMode,
    taskCandidates.length,
  ]);

  const activeMode: InspectMode =
    selectedMode && availableModes.some((mode) => mode.id === selectedMode)
      ? selectedMode
      : (availableModes[0]?.id ?? "preview");

  function switchMode(next: InspectMode) {
    setSelectedMode(next);
    if (next === "ticket") return;
    if (next === "changes" && modeOfTab(activeTab) !== "changes") {
      const target =
        openTabs.find((tab) => tab.kind === "diff") ??
        changeCandidates[0]?.target;
      if (target) store.open(target);
    } else if (next === "preview" && modeOfTab(activeTab) !== "preview") {
      const target =
        openTabs.find((tab) => modeOfTab(tab) === "preview") ??
        previewCandidates[0]?.target;
      if (target) store.open(target);
    } else if (next === "tasklog" && modeOfTab(activeTab) !== "tasklog") {
      const target =
        openTabs.find((tab) => modeOfTab(tab) === "tasklog") ??
        taskCandidates[0]?.target;
      if (target) store.open(target);
    }
  }

  const stageRef = useRef<HTMLDivElement>(null);
  const lastFocusedTab = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (activeMode === "ticket" || !activeTab) {
      lastFocusedTab.current = null;
      return;
    }
    if (lastFocusedTab.current === activeTab.key) return;
    lastFocusedTab.current = activeTab.key;
    const focused = document.activeElement;
    if (
      focused?.closest(".inspect-tabs") ||
      focused?.closest(".diff-file-switcher") ||
      focused?.closest(".floating-composer-pill")
    ) {
      return;
    }
    focusChatFilePreview(stageRef.current);
  }, [activeMode, activeTab]);

  // Maximized floating composer pill state
  const [inspectorRoot, setInspectorRoot] = useState<HTMLDivElement | null>(
    null,
  );
  const floatingInputRef = useRef<HTMLTextAreaElement>(null);
  const floatingRetryRef = useRef<(() => void) | null>(null);
  const showFloatingComposer =
    maximized && !compact && chat.has_composer && chat.retention !== "trashed";
  const draft = draftOf(client, chat.id);
  const { items: draftFiles } = useSyncExternalStore(
    draft.subscribe,
    draft.snapshot,
  );
  const hasImages = draftFiles.some(
    (file) =>
      file.state === "ready" && file.content.dataUrl.startsWith("data:image/"),
  );
  const codex = chat.harness.id === "codex";
  const permission = chat.settings?.permission;
  const { commands, openers } = useCodexCommands(
    codex,
    Boolean(permission?.changeable && shownOf(permission)),
  );
  const fallbackMentions = useMemo<ComposerMentions>(
    () => ({
      records: (query) => client.searchRecords(query),
      linked: chat.links,
      ...(!chat.folder.missing && {
        folder: {
          name: chat.folder.name,
          files: (query: string) => client.folderFiles(chat.folder.path, query),
        },
      }),
      commands: chat.commands.length ? chat.commands : commands,
      ...(codex &&
        !chat.folder.missing && {
          skills: {
            folder: chat.folder.path,
            load: () => client.harnessSkills("codex", chat.folder.path),
          },
        }),
      harness: chat.harness.id,
    }),
    [
      chat.commands,
      chat.folder,
      chat.harness.id,
      chat.links,
      client,
      commands,
      codex,
    ],
  );
  const submitDirect = useCallback(
    async (
      action: "send" | "queue",
      text: string,
      linksToSend: LinkRef[],
      attachmentsToSend?: ChatAttachmentInput[],
    ): Promise<SaveResult> => {
      if (attachmentsToSend) {
        await client[action](chat.id, text, linksToSend, attachmentsToSend);
      } else {
        await client[action](chat.id, text, linksToSend);
      }
      return undefined;
    },
    [chat.id, client],
  );

  const stageTab =
    activeTab && modeOfTab(activeTab) === activeMode
      ? activeTab
      : activeMode === "changes"
        ? (openTabs.find((tab) => tab.kind === "diff") ?? null)
        : activeMode === "preview"
          ? (openTabs.find((tab) => modeOfTab(tab) === "preview") ?? null)
          : activeMode === "tasklog"
            ? (openTabs.find((tab) => modeOfTab(tab) === "tasklog") ?? null)
            : null;

  const isTargetSelected = (target: ChatFileTarget) => {
    if (!stageTab || target.kind !== stageTab.kind) return false;
    switch (target.kind) {
      case "diff":
        return stageTab.kind === "diff" && target.path === stageTab.path;
      case "sent":
        return stageTab.kind === "sent" && target.file.id === stageTab.file.id;
      case "image":
        return stageTab.kind === "image" && target.path === stageTab.path;
      case "background-task":
        return (
          stageTab.kind === "background-task" &&
          target.taskId === stageTab.taskId
        );
      case "output":
        return stageTab.kind === "output" && target.id === stageTab.id;
      case "attachment":
        return (
          stageTab.kind === "attachment" &&
          ("uri" in target.target && "uri" in stageTab.target
            ? target.target.uri === stageTab.target.uri
            : "id" in target.target &&
              "id" in stageTab.target &&
              target.target.id === stageTab.target.id)
        );
    }
  };

  return (
    <div className="chat-inspector" ref={setInspectorRoot}>
      <div className="detail-header inspect-header">
        <button
          type="button"
          className="inspect-back-crumb"
          aria-label="Back to Chat details"
          onClick={onBackToDetails}
        >
          <ArrowLeft size={14} aria-hidden />
          <span>Chat details</span>
        </button>
        <div className="detail-actions">
          {!compact && (
            <IconButton
              label={maximized ? "Restore inspector" : "Maximize inspector"}
              aria-pressed={maximized}
              onClick={onToggleMaximize}
            >
              {maximized ? (
                <Minimize2 aria-hidden />
              ) : (
                <Maximize2 aria-hidden />
              )}
            </IconButton>
          )}
          <IconButton label="Close Artifact inspector" onClick={onClose}>
            <X aria-hidden />
          </IconButton>
        </div>
      </div>
      <Tabs.Root
        className="inspect-tabs-root"
        activationMode="manual"
        value={activeMode}
        onValueChange={(next) => switchMode(next as InspectMode)}
      >
        <Tabs.List aria-label="Artifact inspector" className="inspect-tabs">
          {availableModes.map((mode) => (
            <Tabs.Trigger key={mode.id} value={mode.id} className="inspect-tab">
              {mode.label}
            </Tabs.Trigger>
          ))}
        </Tabs.List>
        {activeMode === "changes" && changeCandidates.length > 0 && (
          <div
            className="diff-file-switcher"
            role="group"
            aria-label="Changed files"
          >
            {changeCandidates.map((entry) => (
              <Tooltip key={entry.key} content={entry.full}>
                <button
                  type="button"
                  className="inspect-file-pill"
                  aria-current={
                    isTargetSelected(entry.target) ? "true" : undefined
                  }
                  onClick={() => store.open(entry.target)}
                >
                  <span className="truncate">{entry.label}</span>
                </button>
              </Tooltip>
            ))}
          </div>
        )}
        {activeMode === "preview" && previewCandidates.length > 1 && (
          <div
            className="diff-file-switcher"
            role="group"
            aria-label="Preview files"
          >
            {previewCandidates.map((entry) => (
              <Tooltip key={entry.key} content={entry.full}>
                <button
                  type="button"
                  className="inspect-file-pill"
                  aria-current={
                    isTargetSelected(entry.target) ? "true" : undefined
                  }
                  onClick={() => store.open(entry.target)}
                >
                  <span className="truncate">{entry.label}</span>
                </button>
              </Tooltip>
            ))}
          </div>
        )}
        {activeMode === "tasklog" && taskCandidates.length > 1 && (
          <div
            className="diff-file-switcher"
            role="group"
            aria-label="Background tasks"
          >
            {taskCandidates.map((entry) => (
              <button
                key={entry.key}
                type="button"
                className="inspect-file-pill"
                aria-current={
                  isTargetSelected(entry.target) ? "true" : undefined
                }
                onClick={() => store.open(entry.target)}
              >
                <span className="truncate">{entry.label}</span>
              </button>
            ))}
          </div>
        )}
        <Tabs.Content value={activeMode} className="inspect-stage">
          {activeMode === "ticket" && besideTicket ? (
            <InspectingChatId.Provider value={chat.id}>
              <ChatTicketPane
                reference={besideTicket.reference}
                chatTitle={chat.title}
                projects={besideTicket.projects}
                plans={besideTicket.plans}
                embedded
                onSelect={besideTicket.onSelect}
                onExpand={besideTicket.onExpand}
                onClose={besideTicket.onClose}
              />
            </InspectingChatId.Provider>
          ) : (
            openTabs.map((tab) => {
              const isStageActive = stageTab?.key === tab.key;
              return (
                <div
                  key={tab.key}
                  ref={isStageActive ? stageRef : undefined}
                  className="inspect-stage-scroll"
                  data-chat-file-preview={isStageActive ? "" : undefined}
                  hidden={!isStageActive}
                  aria-hidden={!isStageActive || undefined}
                  inert={!isStageActive}
                  tabIndex={-1}
                  {...(tab.kind !== "sent" &&
                    tab.kind !== "image" && {
                      role: "region",
                      "aria-label": tab.title,
                    })}
                >
                  <ChatFileStage
                    chatId={chat.id}
                    tab={tab}
                    active={isStageActive}
                  />
                </div>
              );
            })
          )}
        </Tabs.Content>
      </Tabs.Root>
      <div className="inspect-footer" />
      {showFloatingComposer && (
        <OverlayBoundary element={inspectorRoot}>
          <div className="floating-composer-pill">
            <Composer
              retryRef={floatingRetryRef}
              key={`${chat.id}:floating`}
              inputRef={floatingInputRef}
              placeholder={composerPlaceholder(chat, false, false, hasImages)}
              draft={draft}
              mentions={fallbackMentions}
              controls={(text, currentAttachments) =>
                composerControls(
                  chat,
                  text,
                  false,
                  currentAttachments,
                  hasImages,
                )
              }
              onSend={(text, linksToSend, attachmentsToSend) =>
                composerBridgeRef?.current
                  ? composerBridgeRef.current.onSend(
                      text,
                      linksToSend,
                      attachmentsToSend,
                    )
                  : submitDirect("send", text, linksToSend, attachmentsToSend)
              }
              onQueue={(text, linksToSend, attachmentsToSend) =>
                composerBridgeRef?.current
                  ? composerBridgeRef.current.onQueue(
                      text,
                      linksToSend,
                      attachmentsToSend,
                    )
                  : submitDirect("queue", text, linksToSend, attachmentsToSend)
              }
              {...((isLive(chat) ||
                chat.can_retry_stop ||
                liveTasks(chat).length > 0) && {
                onStop: () => {
                  if (composerBridgeRef?.current?.onStop) {
                    composerBridgeRef.current.onStop();
                    return;
                  }
                  void client.stop(chat.id).catch(() => {});
                },
              })}
              stopLabel={stopWords(chat)}
              stopKey={turnRuns(chat)}
              stopping={chat.stopping}
              leading={
                <ComposerControls
                  chat={chat}
                  inputRef={floatingInputRef}
                  openers={openers}
                  onChange={(setting, value) => {
                    if (composerBridgeRef?.current) {
                      composerBridgeRef.current.onChangeSetting(setting, value);
                      return;
                    }
                    void client.changeSetting(chat.id, setting, value);
                  }}
                />
              }
              {...(chat.context && {
                beforeStop: (
                  <ContextCount
                    chat={chat}
                    context={chat.context}
                    asOf={lastAsk(items)}
                    returnTo={floatingInputRef}
                  />
                ),
              })}
            />
          </div>
        </OverlayBoundary>
      )}
    </div>
  );
}
