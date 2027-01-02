import { Visibility } from "@/lib/workspace-reads";
import {
  useContext,
  useLayoutEffect,
  useRef,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import {
  File,
  FileDiff,
  FileText,
  Globe,
  Image,
  MessageSquare,
  PenTool,
  Terminal,
  X,
} from "@/lib/icons";
import { Tabs } from "radix-ui";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { IconButton } from "@/components/ui/icon-button";
import { Spinner } from "@/components/ui/spinner";
import { FileTabRows } from "./chat-menus";
import { absolutePath, useChatMenuActions } from "./chat-menu-actions";
import { ChatFileStage } from "./ChatFileStage";
import { BackgroundTasksContext } from "./background-task-context";
import { isPersistent, KIND_ICONS } from "./background-task-words";
import { focusChatFilePreview } from "./chat-file-tabs";
import { type OwnerTabs, type TabTarget } from "@/features/tabs/owner-tabs";

const CONVERSATION = "conversation";
const icons = {
  attachment: File,
  sent: File,
  diff: FileDiff,
  "pull-request": FileDiff,
  "turn-changes": FileDiff,
  image: Image,
  pictures: Image,
  output: Terminal,
  "background-task": Terminal,
  document: FileText,
  record: File,
  terminal: Terminal,
  browser: Globe,
  file: File,
  chat: MessageSquare,
  "new-design": PenTool,
} satisfies Record<TabTarget["kind"], typeof File>;
// The tab bar is 40px with a 2px underline under the current tab (T-UB609 r2).
const tabClass =
  "inline-flex h-full min-w-0 items-center gap-1.5 px-2 text-xs text-muted-foreground hover:text-foreground data-[state=active]:font-medium data-[state=active]:text-foreground focus-visible:outline-2 focus-visible:outline-(--ring)";

/** The conversation has one return control, whatever agent it currently shows. */
export function ChatFileTabs({
  chatId,
  conversation,
  folder,
  store,
  onReturn,
  visible = true,
  belowTabs,
  children,
}: {
  chatId: string;
  conversation: string;
  /** The Chat's folder, which a relative tab path is read against. */
  folder?: string;
  store: OwnerTabs;
  onReturn: () => void;
  visible?: boolean;
  belowTabs?: ReactNode;
  children: ReactNode;
}) {
  const { open, active, selectionVersion } = useSyncExternalStore(
    store.subscribe,
    store.snapshot,
  );
  const { tasks } = useContext(BackgroundTasksContext);
  const stage = useRef<HTMLDivElement>(null);
  const conversationTab = useRef<HTMLButtonElement>(null);
  const prior = useRef(selectionVersion);
  useLayoutEffect(() => {
    if (
      active &&
      prior.current !== selectionVersion &&
      !document.activeElement?.closest('[role="tablist"]')
    ) {
      focusChatFilePreview(stage.current);
    }
    prior.current = selectionVersion;
  }, [active, selectionVersion]);
  const menu = useChatMenuActions(chatId);
  function close(key: string) {
    store.close(key);
    if (open.length === 1) onReturn();
    else conversationTab.current?.focus({ preventScroll: true });
  }
  return (
    <Tabs.Root
      className="flex min-h-0 min-w-0 flex-1 flex-col"
      activationMode="manual"
      value={active ?? CONVERSATION}
      onValueChange={(next) =>
        store.select(next === CONVERSATION ? null : next)
      }
    >
      {!!open.length && (
        <Tabs.List aria-label="Chat file previews" className="chat-file-tabs">
          <ContextMenuTarget
            label={`${conversation} tab actions`}
            ring="chip"
            selected={active === null}
            menu={() => (
              <FileTabRows
                main
                actions={menu}
                onClose={() => {}}
                canCloseOthers
                canCloseRight
                onCloseOthers={() => {
                  store.closeOthers(null);
                  onReturn();
                }}
                onCloseRight={() => {
                  store.closeToRight(null);
                  onReturn();
                }}
              />
            )}
          >
            <Tabs.Trigger
              className={`${tabClass} relative`}
              data-underline={active === null ? "" : undefined}
              ref={conversationTab}
              value={CONVERSATION}
              onClick={() => store.select(null)}
            >
              <span className="max-w-40 truncate">{conversation}</span>
            </Tabs.Trigger>
          </ContextMenuTarget>
          {open.map((tab, index) => {
            const task =
              tab.kind === "background-task"
                ? tasks.find((one) => one.id === tab.taskId)
                : undefined;
            const Icon = task ? KIND_ICONS[task.kind] : icons[tab.kind];
            const spinning = task?.state === "running" && !isPersistent(task);
            const path =
              tab.kind === "file" || tab.kind === "diff" || tab.kind === "image"
                ? absolutePath(folder, tab.path)
                : undefined;
            return (
              <div
                key={tab.key}
                className="group relative flex max-w-56 shrink-0 items-center"
                data-underline={active === tab.key ? "" : undefined}
                data-active={active === tab.key ? "" : undefined}
              >
                <ContextMenuTarget
                  label={`${tab.title} tab actions`}
                  ring="chip"
                  selected={active === tab.key}
                  menu={() => (
                    <FileTabRows
                      main={false}
                      path={path}
                      actions={menu}
                      canCloseOthers={open.length > 1}
                      canCloseRight={index < open.length - 1}
                      onClose={() => close(tab.key)}
                      onCloseOthers={() => store.closeOthers(tab.key)}
                      onCloseRight={() => store.closeToRight(tab.key)}
                    />
                  )}
                >
                  <Tabs.Trigger
                    value={tab.key}
                    onClick={() => store.select(tab.key)}
                    className={tabClass}
                    aria-keyshortcuts="Delete"
                    onKeyDown={(event) => {
                      if (event.key === "Delete") {
                        event.preventDefault();
                        close(tab.key);
                      }
                    }}
                  >
                    {spinning ? (
                      <Spinner size={12} aria-hidden />
                    ) : (
                      <Icon className="size-4 shrink-0" aria-hidden />
                    )}
                    <span className="truncate">{tab.title}</span>
                  </Tabs.Trigger>
                </ContextMenuTarget>
                <IconButton
                  label={`Close ${tab.title}`}
                  size="icon-card"
                  className="size-5 invisible group-hover:visible group-data-[active]:visible group-focus-within:visible"
                  tabIndex={-1}
                  onClick={() => close(tab.key)}
                >
                  <X aria-hidden />
                </IconButton>
              </div>
            );
          })}
        </Tabs.List>
      )}
      {belowTabs}
      {/* Both panels occupy the same grid cell. Keeping the transcript laid out
          preserves its reading anchor while changes arrive behind a preview. */}
      <div className="grid min-h-0 min-w-0 flex-1 grid-cols-1 grid-rows-1">
        <Tabs.Content
          value={CONVERSATION}
          {...(!open.length && {
            role: "presentation",
            "aria-labelledby": undefined,
          })}
          forceMount
          aria-hidden={active !== null || undefined}
          inert={active !== null}
          className="col-start-1 row-start-1 flex min-h-0 min-w-0 flex-col aria-hidden:invisible"
          tabIndex={-1}
        >
          <Visibility hidden={!visible || active !== null}>
            {children}
          </Visibility>
        </Tabs.Content>
        {open.map((tab) => (
          <Tabs.Content
            key={tab.key}
            value={tab.key}
            ref={active === tab.key ? stage : undefined}
            data-chat-file-preview={active === tab.key ? "" : undefined}
            forceMount
            aria-hidden={active !== tab.key || undefined}
            inert={active !== tab.key}
            className="col-start-1 row-start-1 flex min-h-0 min-w-0 flex-col aria-hidden:invisible"
          >
            <ChatFileStage
              chatId={chatId}
              tab={tab}
              active={visible && active === tab.key}
            />
          </Tabs.Content>
        ))}
      </div>
    </Tabs.Root>
  );
}
