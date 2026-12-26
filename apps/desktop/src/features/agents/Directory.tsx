import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { ShellLeading } from "@/components/ui/list-header";
import { IconButton } from "@/components/ui/icon-button";
import { SearchInput } from "@/components/ui/search-input";
import { Spinner } from "@/components/ui/spinner";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import {
  askedPlace,
  dayTime,
  elapsed,
  type AgentActivity,
  type AgentItem,
  type AgentNow,
} from "@/features/agents/activity";
import { AgentFace } from "@/features/agents/AgentFace";
import type { Agent } from "@/features/agents/client";
import { proposalsRead } from "@/features/agents/reads";
import { RecentRow } from "@/features/agents/RecentRow";
import type { OpenAgents } from "@/features/agents/route";
import { useAgentActivity } from "@/features/agents/use-activity";
import { useOpenItem } from "@/features/agents/use-open-item";
import { useChatClient } from "@/features/chats/client";
import { hasDraft } from "@/features/chats/drafts";
import { useChatFeature } from "@/features/chats/use-chats";
import { useNow } from "@/features/chats/use-now";
import { compactAgo, plural } from "@/lib/format";
import { useRead } from "@/lib/workspace-reads";

const RECENT = 3;
/** A list this short is read whole; sorting it by what each does only moves rows. */
const FLAT_AT_MOST = 8;

type Group = { label: string; agents: Agent[] };

/** Agents by what they are doing now. */
function grouped(
  agents: readonly Agent[],
  activity: ReadonlyMap<string, AgentActivity>,
): Group[] {
  const of = (kind: AgentNow["kind"]) =>
    agents.filter(
      (agent) => (activity.get(agent.id)?.now.kind ?? "available") === kind,
    );
  return [
    { label: "Needs you", agents: of("needs") },
    { label: "Working", agents: of("working") },
    { label: "Available", agents: of("available") },
    { label: "Unavailable", agents: of("unavailable") },
  ].filter((group) => group.agents.length > 0);
}

/**
 * The newest work. A flat directory says nothing on its rows, so everything
 * that waits on the person stays here whatever its age.
 */
function recentWork(items: AgentItem[], flat: boolean) {
  items.sort((left, right) => right.at.localeCompare(left.at));
  if (!flat)
    return items.filter((item) => item.group !== "waiting").slice(0, RECENT);
  const needs = items.filter((item) => item.group === "needs");
  const rest = items
    .filter((item) => item.group !== "needs")
    .slice(0, Math.max(0, RECENT - needs.length));
  return items.filter((item) => needs.includes(item) || rest.includes(item));
}

/** Every saved Agent with what it is doing, each a press away from its Chat. */
export function Directory({
  agents,
  go,
  onOpenChats,
}: {
  agents: readonly Agent[];
  go: OpenAgents;
  onOpenChats?: (() => void) | undefined;
}) {
  const [query, setQuery] = useState("");
  const [onlyDrafts, setOnlyDrafts] = useState(false);
  const [recentOpen, setRecentOpen] = useState(true);
  const { activity, agentChats, known, failure, retry } = useAgentActivity();
  const proposals = useRead(proposalsRead, null).value ?? [];
  const { requestChat } = useChatFeature();
  const client = useChatClient();
  const openItem = useOpenItem(go);

  const drafted = new Set(
    agents
      .filter(
        (agent) =>
          hasDraft(client, `agent:${agent.id}`) ||
          agentChats?.some(
            (entry) =>
              entry.agent_id === agent.id &&
              entry.chat_ids.some((id) => hasDraft(client, id)),
          ),
      )
      .map((agent) => agent.id),
  );
  const filtering = onlyDrafts && drafted.size > 0;
  const words = query.trim().toLowerCase().replace(/^@/, "");
  const shown = agents.filter(
    (agent) =>
      (!filtering || drafted.has(agent.id)) &&
      `${agent.name} ${agent.handle} ${agent.description}`
        .toLowerCase()
        .includes(words),
  );
  // Chosen once, when the page first knows what the Agents do, so that rows
  // do not move between layouts while the person reads them.
  const [layout, setLayout] = useState<"flat" | "grouped" | null>(null);
  if (layout === null && known)
    setLayout(
      agents.length > FLAT_AT_MOST &&
        agents.some(
          (agent) =>
            (activity.get(agent.id)?.now.kind ?? "available") !== "available",
        )
        ? "grouped"
        : "flat",
    );
  const busy = layout === "grouped";
  const groups = busy
    ? grouped(shown, activity)
    : [{ label: "", agents: shown }];
  const now = useNow(busy);
  const byName = new Map(agents.map((agent) => [agent.id, agent]));
  const recent = recentWork(
    [...activity.values()].flatMap((entry) => entry.items),
    !busy,
  );

  return (
    <section className="agent-page" aria-label="Agents">
      <header className="agent-bar">
        <ShellLeading navOnly />
        <DesktopIcon name="Bot" />
        <strong>Agents</strong>
        <div className="agent-bar-actions">
          {proposals.length > 0 && (
            <Button
              variant="ghost-foreground"
              size="control"
              onClick={() => go({ page: "suggestions" })}
            >
              <DesktopIcon name="History" data-icon="inline-start" />
              {plural(proposals.length, "suggestion")}
            </Button>
          )}
          <Button
            variant="ghost-foreground"
            size="control"
            onClick={() => requestChat({ kind: "new" })}
          >
            <DesktopIcon name="SquarePen" data-icon="inline-start" />
            <span className="agent-bar-wide">New Chat</span>
          </Button>
          <Button
            variant="ghost-foreground"
            size="control"
            onClick={() => go({ page: "requests" })}
          >
            <DesktopIcon name="Inbox" data-icon="inline-start" />
            Requests
          </Button>
          <Button size="control" onClick={() => go({ page: "new" })}>
            <DesktopIcon name="Plus" data-icon="inline-start" />
            New Agent
          </Button>
        </div>
      </header>
      <div className="agent-scroll q-scroll">
        <div className="agent-ledger">
          <div className="agent-tools">
            <h1>Personal Agents</h1>
            {agents.length > 0 && (
              <>
                <span className="agent-count" aria-live="polite">
                  {shown.length}
                </span>
                <div className="agent-tools-end">
                  {drafted.size > 0 && (
                    <Button
                      variant={filtering ? "secondary" : "ghost"}
                      size="control"
                      aria-pressed={filtering}
                      onClick={() => setOnlyDrafts(!filtering)}
                    >
                      <DesktopIcon name="Pencil" data-icon="inline-start" />
                      Drafts {drafted.size}
                    </Button>
                  )}
                  <span className="agent-find">
                    <SearchInput
                      variant="filled"
                      aria-label="Find an Agent"
                      placeholder="Find an Agent…"
                      value={query}
                      onValueChange={setQuery}
                    />
                  </span>
                </div>
              </>
            )}
          </div>
          {failure && (
            <FailureAlert size="compact" failure={failure} onRetry={retry} />
          )}
          {agents.length === 0 ? (
            <div className="agent-none">
              <DesktopIcon name="Bot" size="inherit" />
              <strong>No Agents yet</strong>
              <p>
                An Agent keeps a name, instructions and memory for the Chats you
                give it.
              </p>
            </div>
          ) : shown.length === 0 ? (
            <div className="agent-none">
              <DesktopIcon name="Search" size="inherit" />
              <strong>No matching Agents</strong>
              <p>Try a name, handle or part of the Agent’s job.</p>
              <Button
                variant="edge"
                size="control"
                onClick={() => {
                  setQuery("");
                  setOnlyDrafts(false);
                }}
              >
                Show all
              </Button>
            </div>
          ) : (
            <div className="agent-groups">
              {groups.map((group) => (
                <section key={group.label || "all"}>
                  {group.label && (
                    <h2 className="agent-group-head">
                      {group.label}
                      <span>{group.agents.length}</span>
                    </h2>
                  )}
                  <ul
                    className="agent-rows"
                    data-grouped={busy || undefined}
                    aria-label={group.label || "Personal Agents"}
                  >
                    {group.agents.map((agent) => (
                      <DirectoryRow
                        key={agent.id}
                        agent={agent}
                        now={rowNow(activity.get(agent.id)?.now, known, busy)}
                        clock={now}
                        grouped={busy}
                        drafted={drafted.has(agent.id)}
                        onChat={(item) =>
                          item
                            ? openItem(item)
                            : go({ page: "home", agentId: agent.id })
                        }
                        onProfile={() =>
                          go({ page: "overview", agentId: agent.id })
                        }
                      />
                    ))}
                  </ul>
                </section>
              ))}
            </div>
          )}
          {!query && !filtering && recent.length > 0 && (
            <>
              <div className="agent-section-head">
                <h2>
                  <Button
                    variant="ghost-foreground"
                    size="heading-disclosure"
                    aria-expanded={recentOpen}
                    onClick={() => setRecentOpen(!recentOpen)}
                  >
                    <DesktopIcon name="ChevronRight" size={14} />
                    Recent work
                  </Button>
                </h2>
                {onOpenChats && (
                  <Button variant="ghost" size="control" onClick={onOpenChats}>
                    All Chats
                    <DesktopIcon
                      name="ArrowRight"
                      size={13}
                      data-icon="inline-end"
                    />
                  </Button>
                )}
              </div>
              {recentOpen && (
                <ul className="agent-recents" aria-label="Recent work">
                  {recent.map((item) => {
                    const agent = byName.get(item.agentId);
                    return (
                      agent && (
                        <RecentRow
                          key={`${item.agentId}/${item.chatId}/${item.work?.request.id}`}
                          lead={<AgentFace agent={agent} />}
                          title={item.title}
                          line={recentLine(agent, item)}
                          item={item}
                          onOpen={() => openItem(item)}
                        />
                      )
                    );
                  })}
                </ul>
              )}
            </>
          )}
        </div>
      </div>
    </section>
  );
}

/** A flat row shows the Agent's job, unless it cannot start work at all. */
function rowNow(now: AgentNow | undefined, known: boolean, grouped: boolean) {
  return known && (grouped || now?.kind === "unavailable") ? now : undefined;
}

/** Ages for today ("6m", "2h"); an older row names its day. */
function rowTime(at: string) {
  const short = compactAgo(at);
  return Date.now() - Date.parse(at) < 24 * 60 * 60 * 1000
    ? short
    : dayTime(at);
}

function recentLine(agent: Agent, item: AgentItem) {
  const { work } = item;
  const about = (
    work
      ? [askedPlace(work).split(" · ").at(-1), work.passage ?? work.question]
      : [item.detail]
  )
    .filter(Boolean)
    .join(" · ");
  return (
    <>
      <span>
        @{agent.handle}
        {about && " ·"}
      </span>{" "}
      {about}
    </>
  );
}

function DirectoryRow({
  agent,
  now,
  clock,
  grouped,
  drafted,
  onChat,
  onProfile,
}: {
  agent: Agent;
  now: AgentNow | undefined;
  clock: number;
  grouped: boolean;
  drafted: boolean;
  onChat: (item: AgentItem | null) => void;
  onProfile: () => void;
}) {
  const item =
    now?.kind === "needs" || now?.kind === "working" ? now.item : null;
  const launch = item ? "Open" : drafted ? "Resume" : "Chat";
  let line: ReactNode = agent.description;
  let full = agent.description;
  let time = "";
  if (now?.kind === "needs") {
    full = now.item.detail ?? now.item.title;
    line = (
      <>
        <StatusDot tone="attention" />
        <strong>{now.item.state}</strong>
        <span className="agent-cut">{full}</span>
      </>
    );
    time = rowTime(now.item.at) ?? "";
  } else if (now?.kind === "working") {
    full = now.item.detail ?? now.item.title;
    line = (
      <>
        <span className="agent-spin" role="img" aria-label="Working">
          <Spinner size={16} />
        </span>
        <span className="agent-cut">{full}</span>
        {now.waiting > 0 && (
          <span className="agent-more">{now.waiting} more waiting</span>
        )}
      </>
    );
    time = elapsed(now.item.at, clock);
  } else if (now?.kind === "unavailable") {
    full = now.why;
    line = <span className="agent-cut">{now.why}</span>;
  } else if (now?.kind === "available") {
    time = (now.lastUsed && rowTime(now.lastUsed)) || "";
  }
  return (
    <li className="agent-row">
      <button
        type="button"
        className="agent-row-open"
        aria-label={`${launch === "Chat" ? "Start Chat with" : launch} ${agent.name} @${agent.handle}`}
        aria-describedby={`agent-line-${agent.id}`}
        onClick={() => onChat(item)}
      >
        <AgentFace agent={agent} />
        <span className="agent-row-identity">
          <Tooltip content={agent.name} overflowOnly>
            <strong>{agent.name}</strong>
          </Tooltip>
          <small>@{agent.handle}</small>
        </span>
        <span
          className="agent-row-line"
          data-live={item ? "" : undefined}
          id={`agent-line-${agent.id}`}
        >
          {typeof line === "string" ? (
            <Tooltip content={full} overflowOnly>
              <span className="agent-cut">{line}</span>
            </Tooltip>
          ) : (
            line
          )}
        </span>
        {drafted && (
          <span className="agent-row-draft">
            <DesktopIcon name="Pencil" size={12} />
            Draft
          </span>
        )}
        {grouped && <span className="agent-row-time">{time}</span>}
        <span className="agent-row-launch">
          <DesktopIcon name="MessageCircle" size={14} />
          {launch}
        </span>
      </button>
      <IconButton
        label={`View profile for @${agent.handle}`}
        tooltipLabel="View profile"
        size="icon-control"
        onClick={onProfile}
      >
        <DesktopIcon name="SlidersHorizontal" />
      </IconButton>
    </li>
  );
}
