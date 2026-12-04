import {
  useLayoutEffect,
  useRef,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { File, FileDiff, Image, Terminal, X } from "lucide-react";
import { Tabs } from "radix-ui";
import { IconButton } from "@/components/ui/icon-button";
import { ChatFileStage } from "./ChatFileStage";
import type { ChatFileTabStore, ChatFileTarget } from "./chat-file-tabs";

const CONVERSATION = "conversation";
const icons = {
  attachment: File,
  sent: File,
  diff: FileDiff,
  image: Image,
  output: Terminal,
} satisfies Record<ChatFileTarget["kind"], typeof File>;
const tabClass =
  "inline-flex h-7 min-w-0 items-center gap-1.5 rounded-sm px-2 text-muted-foreground hover:text-foreground data-[state=active]:bg-(--surface) data-[state=active]:text-foreground focus-visible:outline-2 focus-visible:outline-(--ring)";

/** The conversation has one return control, whatever agent it currently shows. */
export function ChatFileTabs({
  chatId,
  conversation,
  store,
  onReturn,
  children,
}: {
  chatId: string;
  conversation: string;
  store: ChatFileTabStore;
  onReturn: () => void;
  children: ReactNode;
}) {
  const { open, active } = useSyncExternalStore(
    store.subscribe,
    store.snapshot,
  );
  const selected = open.find((tab) => tab.key === active);
  const stage = useRef<HTMLDivElement>(null);
  const conversationTab = useRef<HTMLButtonElement>(null);
  const prior = useRef(active);
  useLayoutEffect(() => {
    if (
      active &&
      prior.current !== active &&
      !document.activeElement?.closest('[role="tablist"]')
    )
      stage.current?.focus({ preventScroll: true });
    prior.current = active;
  }, [active]);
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
        <Tabs.List
          aria-label="Chat file previews"
          className="flex shrink-0 items-center gap-1 overflow-auto border-b border-(--group-hairline) px-3 py-1"
        >
          <Tabs.Trigger
            className={tabClass}
            ref={conversationTab}
            value={CONVERSATION}
          >
            <span className="max-w-40 truncate">{conversation}</span>
          </Tabs.Trigger>
          {open.map((tab) => {
            const Icon = icons[tab.kind];
            return (
              <div
                key={tab.key}
                className="flex max-w-56 shrink-0 items-center rounded-sm data-[active]:bg-(--surface)"
                data-active={active === tab.key ? "" : undefined}
              >
                <Tabs.Trigger
                  value={tab.key}
                  className={tabClass}
                  aria-keyshortcuts="Delete"
                  onKeyDown={(event) => {
                    if (event.key === "Delete") {
                      event.preventDefault();
                      close(tab.key);
                    }
                  }}
                >
                  <Icon className="size-4 shrink-0" aria-hidden />
                  <span className="truncate">{tab.title}</span>
                </Tabs.Trigger>
                <IconButton
                  label={`Close ${tab.title}`}
                  size="icon-xs"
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
          {children}
        </Tabs.Content>
        {selected && (
          <Tabs.Content
            value={selected.key}
            ref={stage}
            className="col-start-1 row-start-1 flex min-h-0 min-w-0 flex-col"
          >
            <ChatFileStage chatId={chatId} tab={selected} />
          </Tabs.Content>
        )}
      </div>
    </Tabs.Root>
  );
}
