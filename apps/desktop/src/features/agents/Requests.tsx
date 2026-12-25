import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert } from "@/components/ui/failure-alert";
import { LoadingRows } from "@/components/ui/loading-rows";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { StatusDot } from "@/components/ui/status-dot";
import { elapsed, type AgentItem } from "@/features/agents/activity";
import { AgentFace } from "@/features/agents/AgentFace";
import type { Agent } from "@/features/agents/client";
import { RequestDetail } from "@/features/agents/RequestDetail";
import type { AgentRoute, OpenAgents } from "@/features/agents/route";
import { useAgentActivity } from "@/features/agents/use-activity";
import { useNow } from "@/features/chats/use-now";
import { compactAgo } from "@/lib/format";

const RECENT = 20;
const EVERY = "all";

/** What Agents wait for from the person, and what they finished lately. */
export function Requests({
  agents,
  route,
  go,
}: {
  agents: readonly Agent[];
  route: Extract<AgentRoute, { page: "requests" }>;
  go: OpenAgents;
}) {
  const { activity, known, failure, chatsFailure, retry } = useAgentActivity();
  const only = agents.find((agent) => agent.id === route.agentId);
  const items = [...activity.values()]
    .flatMap((entry) => entry.items)
    .filter((item) => !only || item.agentId === only.id)
    .filter((item) => item.group !== "waiting")
    .sort((left, right) => right.at.localeCompare(left.at));
  const groups = [
    { label: "Needs you", rows: items.filter((i) => i.group === "needs") },
    { label: "Working", rows: items.filter((i) => i.group === "working") },
    {
      label: "Recent",
      rows: items.filter((i) => i.group === "recent").slice(0, RECENT),
    },
  ].filter((group) => group.rows.length > 0);
  const shown = groups.flatMap((group) => group.rows);
  const keyOf = (item: AgentItem) => `${item.agentId}:${item.chatId}`;
  const chosen = shown.find((item) => keyOf(item) === route.requestId);
  // The request on screen stays there: a newer one, or its own answer moving
  // it down the list, must not put other buttons under the pointer.
  const [held, setHeld] = useState<string>();
  const open = chosen ?? shown.find((item) => keyOf(item) === held) ?? shown[0];
  if (known && open && keyOf(open) !== held) setHeld(keyOf(open));
  const now = useNow(groups.some((group) => group.label === "Working"));
  const filter = only ? { agentId: only.id } : {};
  const face = new Map(agents.map((agent) => [agent.id, agent]));
  const problem = failure ?? chatsFailure;

  return (
    <div className="agent-requests" data-chosen={chosen ? "" : undefined}>
      <section className="agent-request-list" aria-label="Agent requests">
        <header className="agent-bar">
          <DesktopIcon name="MessagesSquare" />
          <strong>Agent requests</strong>
          <div className="agent-bar-actions">
            <Button
              variant="ghost-foreground"
              size="compact"
              onClick={() => go({ page: "directory" })}
            >
              Agents
              <DesktopIcon name="ChevronRight" data-icon="inline-end" />
            </Button>
          </div>
        </header>
        <div className="agent-scroll">
          <Select
            value={only?.id ?? EVERY}
            onValueChange={(value) =>
              go({
                page: "requests",
                ...(value !== EVERY && { agentId: value }),
              })
            }
          >
            <SelectTrigger
              aria-label="Show requests for"
              variant="filled"
              size="compact"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={EVERY}>All Agents</SelectItem>
              {agents.map((agent) => (
                <SelectItem key={agent.id} value={agent.id}>
                  {agent.name} · @{agent.handle}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          {problem && (
            <FailureAlert size="compact" failure={problem} onRetry={retry} />
          )}
          {!known && !problem && <LoadingRows kind="side" />}
          {groups.map((group) => (
            <section key={group.label}>
              <h2 className="agent-group-head">
                {group.label} <span>{group.rows.length}</span>
              </h2>
              <ul aria-label={group.label}>
                {group.rows.map((item) => {
                  const agent = face.get(item.agentId);
                  return (
                    agent && (
                      <li key={`${item.agentId}:${item.chatId}`}>
                        <RequestRow
                          agent={agent}
                          item={item}
                          clock={now}
                          current={item === open}
                          onOpen={() =>
                            go({
                              page: "requests",
                              ...filter,
                              requestId: `${item.agentId}:${item.chatId}`,
                            })
                          }
                        />
                      </li>
                    )
                  );
                })}
              </ul>
            </section>
          ))}
          {known && shown.length === 0 && (
            <EmptyState
              size="inline"
              plain
              description="No requests yet. Choose an Agent to start a Chat."
            />
          )}
        </div>
      </section>
      {open && face.has(open.agentId) ? (
        <RequestDetail
          key={`${open.agentId}:${open.chatId}`}
          agent={face.get(open.agentId) as Agent}
          item={open}
          go={go}
          onBack={() => go({ page: "requests", ...filter })}
        />
      ) : (
        <section className="agent-page agent-request-detail">
          {known && (
            <EmptyState
              size="hint"
              title="No requests to review"
              className="flex-1"
            />
          )}
        </section>
      )}
    </div>
  );
}

function RequestRow({
  agent,
  item,
  clock,
  current,
  onOpen,
}: {
  agent: Agent;
  item: AgentItem;
  clock: number;
  current: boolean;
  onOpen: () => void;
}) {
  const working = item.group === "working";
  return (
    <button
      type="button"
      className="agent-request"
      aria-current={current ? "true" : undefined}
      onClick={onOpen}
    >
      <AgentFace agent={agent} />
      <span className="agent-row-text">
        <strong>{item.title}</strong>
        <small>
          {item.group === "needs" && <StatusDot tone="attention" />}
          {item.unseen && item.group === "recent" && (
            <StatusDot tone="unread" />
          )}
          {working && (
            <span className="agent-spin animate-spin">
              <DesktopIcon name="LoaderCircle" size={14} />
            </span>
          )}
          <span className="agent-cut">{requestLine(item)}</span>
        </small>
      </span>
      <span className="sr-only">@{agent.handle}</span>
      <time dateTime={item.at}>
        {working ? elapsed(item.at, clock) : compactAgo(item.at)}
      </time>
    </button>
  );
}

function requestLine(item: AgentItem) {
  if (item.group === "needs")
    return item.state === "Question" && item.detail ? item.detail : item.state;
  return [item.state, item.group === "working" ? item.detail : null]
    .filter(Boolean)
    .join(" · ");
}
