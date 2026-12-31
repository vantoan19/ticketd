/** The tab of an agent's browser: one pane, or two side by side. */
import {
  Component,
  useContext,
  useEffect,
  useState,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { RecordLink } from "@/components/ui/record-link";
import { useChatList, useChatRequests } from "@/features/chats/chat-contexts";
import { TriangleAlert } from "@/lib/icons";
import type { OwnerTab, OwnerTabs } from "../../owner-tabs";
import type { AgentBrowserPair } from "../../tab-targets";
import { AgentBrowserPane } from "./AgentBrowserPane";
import { bothOf, pairSlots } from "./pair";
import { agentBrowserTarget } from "./placement";
import {
  AgentBrowserClientContext,
  loadAgentBrowserClient,
  useAgentBrowsers,
  WideTabsContext,
} from "./store";

type Tab = Extract<OwnerTab, { kind: "agent-browser" }>;

/** A pane that fails says so in its place; its browser can still be stopped. */
class PaneBoundary extends Component<
  { onStop: () => void; children: ReactNode },
  { failed: boolean }
> {
  override state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  override render() {
    if (!this.state.failed) return this.props.children;
    return (
      <section className="browser-tab agent-browser">
        <div className="browser-page blank" role="alert">
          <EmptyState
            icon={<TriangleAlert />}
            title="This browser can’t be shown"
            description="It goes on until you stop it."
            action={
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={this.props.onStop}
              >
                Stop
              </Button>
            }
          />
        </div>
      </section>
    );
  }
}

function ChatLine({ chat, title }: { chat: string; title: string }) {
  const { requestChat } = useChatRequests();
  return (
    <div className="ab-chat">
      Chat
      <RecordLink
        onClick={() =>
          requestChat({ kind: "open", chatId: chat, retention: "active" })
        }
      >
        {title}
      </RecordLink>
    </div>
  );
}

export function AgentBrowserTab({
  tab,
  store,
  active,
}: {
  tab: Tab;
  store: OwnerTabs;
  active: boolean;
}) {
  const given = useContext(AgentBrowserClientContext);
  const wideTabs = useContext(WideTabsContext);
  const browsers = useAgentBrowsers();
  const pair = tab.pair;
  const slots = pair && pairSlots(pair.slots, browsers);
  const chats = useChatList("active", Boolean(pair))?.chats;
  const [big, setBig] = useState<number | null>(null);

  function show(next: AgentBrowserPair | undefined) {
    store.update(tab.key, (current) =>
      current.kind === "agent-browser" ? { ...current, pair: next } : current,
    );
  }
  // A place that got a new browser keeps it, also while the tab is not on screen.
  useEffect(() => {
    if (pair && slots && slots !== pair.slots) show({ ...pair, slots });
  });

  function showBoth(found: NonNullable<ReturnType<typeof bothOf>>) {
    const widened = wideTabs !== null && !wideTabs.wide;
    setBig(null);
    show({ ...found, widened });
    if (widened) wideTabs.toggle();
  }

  function showOne({ own, widened }: AgentBrowserPair) {
    const id = slots![own]!.id;
    const mine = browsers.find((one) => one.id === id);
    show(undefined);
    if (mine && id !== tab.browserId)
      store.replace(tab.key, agentBrowserTarget(mine, tab.harness));
    if (widened && wideTabs?.wide) wideTabs.toggle();
    // The pressed button may have gone with its pane.
    requestAnimationFrame(() => {
      if (document.activeElement === document.body)
        document
          .querySelector<HTMLElement>(`[data-browser="${id}"] button`)
          ?.focus();
    });
  }

  async function stop(id: string) {
    const client = await loadAgentBrowserClient(given);
    await client.control(id, "stop").catch(() => {});
  }

  const found = pair ? null : bothOf(tab.browserId, browsers);
  const places = slots ?? [{ id: tab.browserId, chat: "", agent: tab.agent }];
  return (
    <div className="ab-set">
      <div
        className={pair ? "ab-pair" : "ab-single"}
        data-big={big ?? undefined}
      >
        {places.map((place, at) => {
          const own = !pair || at === pair.own;
          const chat = chats?.find((one) => one.id === place.chat);
          const harness = own
            ? tab.harness
            : chat?.harness_id
              ? { id: chat.harness_id, name: chat.harness_name ?? "The agent" }
              : { id: "", name: "The agent" };
          return (
            <PaneBoundary key={place.id} onStop={() => void stop(place.id)}>
              <AgentBrowserPane
                browserId={place.id}
                agent={place.agent}
                harness={harness}
                active={active}
                onClose={() => store.close(tab.key)}
                both={
                  pair
                    ? { label: "Show one", run: () => showOne(pair) }
                    : found
                      ? {
                          label: "Show both browsers",
                          run: () => showBoth(found),
                        }
                      : undefined
                }
                pair={
                  pair && {
                    big: big === at,
                    folded: big !== null && big !== at,
                    toggle: () => setBig(big === at ? null : at),
                    chat: (
                      <ChatLine
                        chat={place.chat}
                        title={chat?.title ?? "Open the Chat"}
                      />
                    ),
                  }
                }
              />
            </PaneBoundary>
          );
        })}
      </div>
    </div>
  );
}
