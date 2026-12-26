import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Spinner } from "@/components/ui/spinner";
import { StatusDot } from "@/components/ui/status-dot";
import {
  askedPlace,
  elapsed,
  type AgentItem,
} from "@/features/agents/activity";
import { AgentFacts } from "@/features/agents/AgentFacts";
import {
  AgentIdentity,
  AgentPage,
  AgentSwitch,
} from "@/features/agents/AgentPage";
import { agentsClient, type Agent } from "@/features/agents/client";
import { AGENT_IDEAS, type AgentIdea } from "@/features/agents/ideas";
import { RecentRow } from "@/features/agents/RecentRow";
import type { OpenAgents } from "@/features/agents/route";
import { useAgentActivity } from "@/features/agents/use-activity";
import { useOpenItem } from "@/features/agents/use-open-item";
import { useChatClient } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { useNow } from "@/features/chats/use-now";

const RUNNING = 5;
const RECENT = 3;

/** One Agent: what it does, what it is working on and how it is set up. */
export function Overview({
  agent,
  agents,
  go,
  onOpenAutomations,
}: {
  agent: Agent;
  agents: readonly Agent[];
  go: OpenAgents;
  onOpenAutomations?: (() => void) | undefined;
}) {
  const [details, setDetails] = useState<"auto" | "open" | "closed">("auto");
  const [all, setAll] = useState(false);
  const { activity } = useAgentActivity();
  const openItem = useOpenItem(go);
  const client = useChatClient();

  const items = activity.get(agent.id)?.items ?? [];
  const queued = items.filter((item) => item.group === "waiting").reverse();
  // Requests that wait on the person join the running ones only while it works.
  const working =
    queued.length > 0 || items.some((item) => item.group === "working");
  const running = working
    ? items
        .filter((item) => item.group === "working" || item.group === "needs")
        // What waits on the person first, then the longest running.
        .sort(
          (left, right) =>
            Number(right.group === "needs") - Number(left.group === "needs") ||
            left.at.localeCompare(right.at),
        )
    : [];
  const recent = items
    .filter((item) => item.group !== "waiting" && !running.includes(item))
    .slice(0, RECENT);
  const now = useNow(running.length > 0);
  const chat = () => go({ page: "home", agentId: agent.id });

  // The idea lands unsent in the Agent's composer; words already there stay.
  const offer = (idea: AgentIdea) => {
    const put = (chatId: string | null) => {
      const draft = draftOf(client, chatId ?? `agent:${agent.id}`);
      if (draft.canPrefill()) draft.setText(idea.prompt, [], true);
      chat();
    };
    agentsClient.home(agent.id).then(
      (home) => put(home.chat_id),
      () => chat(),
    );
  };

  return (
    <AgentPage
      label={`${agent.name} overview`}
      back={{ label: "Agents", onClick: () => go({ page: "directory" }) }}
      title={
        <AgentSwitch
          label="Overview"
          agents={agents}
          current={agent}
          onSwitch={(next) => go({ page: "overview", agentId: next.id })}
          onNew={() => go({ page: "new" })}
        />
      }
      actions={
        <>
          <Button
            variant="ghost-foreground"
            size="control"
            onClick={() =>
              go({ page: "profile", agentId: agent.id, tab: "profile" })
            }
          >
            <DesktopIcon name="SlidersHorizontal" data-icon="inline-start" />
            Edit profile
          </Button>
          <span className="agent-facts-show" data-state={details}>
            <IconButton
              label="Show details"
              size="icon-control"
              onClick={() => setDetails("open")}
            >
              <DesktopIcon name="PanelRight" />
            </IconButton>
          </span>
        </>
      }
      aside={
        <AgentFacts
          agent={agent}
          state={details}
          onClose={() => setDetails("closed")}
          go={go}
          onOpenAutomations={onOpenAutomations}
        />
      }
    >
      <div>
        <AgentIdentity agent={agent} />
        {agent.description && <p className="agent-job">{agent.description}</p>}
        <Button size="control" onClick={chat}>
          <DesktopIcon name="MessageCircle" data-icon="inline-start" />
          Start Chat
        </Button>

        {running.length + queued.length > 0 && (
          <section className="agent-now" aria-label="Working on">
            <div className="agent-section-head">
              <h2>
                Working on<span>{running.length}</span>
              </h2>
            </div>
            <ul>
              {(all ? running : running.slice(0, RUNNING)).map((item) => (
                <RunningRow
                  key={item.chatId}
                  item={item}
                  clock={now}
                  onOpen={() => openItem(item)}
                />
              ))}
            </ul>
            {!all && running.length > RUNNING && (
              <div className="agent-more-rows">
                <Button
                  variant="ghost"
                  size="control"
                  onClick={() => setAll(true)}
                >
                  Show {running.length - RUNNING} more
                </Button>
              </div>
            )}
            {queued.length > 0 && (
              <details className="agent-waiting">
                <summary>
                  Waiting <span>{queued.length}</span>
                  <span>The next one starts when one finishes</span>
                  <DesktopIcon name="ChevronRight" size={14} />
                </summary>
                <ul>
                  {queued.map((item) => (
                    <RunningRow
                      key={item.work?.request.id ?? item.chatId}
                      item={item}
                      onOpen={() => openItem(item)}
                    />
                  ))}
                </ul>
              </details>
            )}
          </section>
        )}

        {running.length + queued.length === 0 && (
          <section
            className="agent-ideas"
            aria-label={`Try with ${agent.name}`}
          >
            <h2>Try with {agent.name}</h2>
            <div>
              {AGENT_IDEAS.map((idea) => (
                <Button
                  key={idea.label}
                  variant="secondary"
                  size="control"
                  onClick={() => offer(idea)}
                >
                  <DesktopIcon
                    name={idea.icon}
                    size={14}
                    data-icon="inline-start"
                  />
                  {idea.label}
                  <DesktopIcon
                    name="ArrowUpRight"
                    size={14}
                    data-icon="inline-end"
                  />
                </Button>
              ))}
            </div>
          </section>
        )}

        {recent.length > 0 && (
          <>
            <div className="agent-section-head">
              <h2>Recent work</h2>
              <Button
                variant="ghost"
                size="control"
                onClick={() => go({ page: "requests", agentId: agent.id })}
              >
                View all
                <DesktopIcon
                  name="ArrowRight"
                  size={14}
                  data-icon="inline-end"
                />
              </Button>
            </div>
            <ul className="agent-recents" aria-label="Recent work">
              {recent.map((item) => (
                <RecentRow
                  key={item.chatId}
                  lead={<DesktopIcon name={workIcon(item)} size={18} />}
                  title={item.title}
                  line={aboutLine(item)}
                  item={item}
                  onOpen={() => openItem(item)}
                />
              ))}
            </ul>
          </>
        )}
      </div>
    </AgentPage>
  );
}

function workIcon(item: AgentItem) {
  if (item.group === "needs" && /approval/i.test(item.state))
    return "ShieldCheck" as const;
  if (item.work?.source.kind === "document") return "FileText" as const;
  if (item.work?.source.kind === "attachment") return "Paperclip" as const;
  return "MessagesSquare" as const;
}

function aboutLine(item: AgentItem) {
  const { work } = item;
  if (!work) return item.detail ?? "";
  return [askedPlace(work).split(" · ").at(-1), work.passage ?? work.question]
    .filter(Boolean)
    .join(" · ");
}

function RunningRow({
  item,
  clock,
  onOpen,
}: {
  item: AgentItem;
  /** Left out for a queued question, which has not started. */
  clock?: number;
  onOpen: () => void;
}) {
  const { work } = item;
  let state: ReactNode = null;
  if (item.group === "needs")
    state = (
      <>
        <StatusDot tone="attention" />
        {item.state}
      </>
    );
  else if (item.group === "working")
    state = (
      <span className="agent-spin" role="img" aria-label="Working">
        <Spinner size={16} />
      </span>
    );
  return (
    <li>
      <button
        type="button"
        className="agent-running"
        aria-label={work?.question ?? item.title}
        aria-describedby={`agent-asked-${item.chatId}-${work?.request.id ?? ""}`}
        onClick={onOpen}
      >
        <span className="agent-row-you" aria-hidden="true">
          <DesktopIcon name="UserRound" />
        </span>
        <span className="agent-row-text">
          <strong>{work?.question ?? item.title}</strong>
          <small id={`agent-asked-${item.chatId}-${work?.request.id ?? ""}`}>
            {work
              ? ["Asked by you", askedPlace(work)].filter(Boolean).join(" · ")
              : (item.detail ?? "Asked by you")}
          </small>
        </span>
        {state && <span className="agent-row-state">{state}</span>}
        {clock !== undefined && (
          <time dateTime={item.at}>{elapsed(item.at, clock)}</time>
        )}
      </button>
    </li>
  );
}
