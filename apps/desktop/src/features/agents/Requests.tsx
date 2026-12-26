import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert } from "@/components/ui/failure-alert";
import { ShellLeading } from "@/components/ui/list-header";
import { LoadingRows } from "@/components/ui/loading-rows";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Spinner } from "@/components/ui/spinner";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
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
/** A longer list is worked through here: rows show state and age, and approvals are answered in place. */
export const LONG_LIST = 8;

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
  const listed = [...activity.values()]
    .flatMap((entry) => entry.items)
    .filter((item) => item.group !== "waiting")
    .sort((left, right) => right.at.localeCompare(left.at));
  // Chosen once, when the lists arrive: answering must not rearrange the page.
  const [long, setLong] = useState<boolean>();
  if (long === undefined && known)
    setLong(
      listed.filter((item) => item.group !== "recent").length +
        Math.min(RECENT, listed.filter((i) => i.group === "recent").length) >
        LONG_LIST,
    );
  const busy = long ?? false;
  const items = listed.filter((item) => !only || item.agentId === only.id);
  const finished = items.filter((i) => i.group === "recent").slice(0, RECENT);
  const today = new Date().toDateString();
  const isToday = (item: AgentItem) =>
    new Date(item.at).toDateString() === today;
  const groups = (
    busy
      ? [
          {
            label: "Needs you",
            rows: items.filter((i) => i.group === "needs"),
          },
          {
            // The longest running first.
            label: "Working",
            rows: items.filter((i) => i.group === "working").reverse(),
          },
          { label: "Answered today", rows: finished.filter(isToday) },
          { label: "Earlier", rows: finished.filter((i) => !isToday(i)) },
        ]
      : [
          {
            label: "Needs you",
            rows: items.filter((i) => i.group === "needs"),
          },
          {
            label: "Recent",
            rows: items.filter((i) => i.group !== "needs").slice(0, RECENT),
          },
        ]
  ).filter((group) => group.rows.length > 0);
  const shown = groups.flatMap((group) => group.rows);
  const keyOf = (item: AgentItem) => `${item.agentId}:${item.chatId}`;
  const chosen = shown.find((item) => keyOf(item) === route.requestId);
  // The request on screen stays there: a newer one, or its own answer moving
  // it down the list, must not put other buttons under the pointer.
  const [held, setHeld] = useState<string>();
  const open = chosen ?? shown.find((item) => keyOf(item) === held) ?? shown[0];
  if (known && open && keyOf(open) !== held) setHeld(keyOf(open));
  const now = useNow(busy && items.some((item) => item.group === "working"));
  const filter = only ? { agentId: only.id } : {};
  // What was just answered, and the request the page opened after it.
  const [sent, setSent] = useState<{
    said: string;
    next: string | undefined;
  }>();
  const needs = items.filter((item) => item.group === "needs");
  function answered(item: AgentItem, choice: string) {
    // The next one that needs the person, below first. The last answer stays.
    const at = needs.indexOf(item);
    const after = needs[at + 1] ?? needs[at - 1];
    const next = after && keyOf(after);
    setSent({ said: `Sent “${choice}” for ${item.title}.`, next });
    if (next) go({ page: "requests", ...filter, requestId: next });
  }
  const face = new Map(agents.map((agent) => [agent.id, agent]));
  const problem = failure ?? chatsFailure;

  return (
    <div
      className="agent-requests"
      data-busy={busy ? "" : undefined}
      data-chosen={chosen ? "" : undefined}
    >
      <p className="sr-only" role="status">
        {sent?.said}
      </p>
      <section className="agent-request-list" aria-label="Agent requests">
        <header className="agent-bar">
          {/* The way back to the sidebar where it is hidden. */}
          <ShellLeading navOnly />
          {!busy && <DesktopIcon name="MessagesSquare" />}
          <strong>Agent requests</strong>
          <div className="agent-bar-actions">
            <Button
              variant="ghost-foreground"
              size="control"
              onClick={() => go({ page: "directory" })}
            >
              Agents
              <DesktopIcon
                name="ChevronRight"
                size={busy ? 16 : 14}
                data-icon="inline-end"
              />
            </Button>
          </div>
        </header>
        <div className="agent-request-scroll">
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
              size="sm"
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
          {problem && <FailureAlert failure={problem} onRetry={retry} />}
          {!known && !problem && <LoadingRows kind="side" />}
          {groups.map((group) => (
            <section key={group.label} className="agent-request-group">
              <h2>
                {group.label} <span>{group.rows.length}</span>
              </h2>
              <ul aria-label={group.label}>
                {group.rows.map((item) => {
                  const agent = face.get(item.agentId);
                  return (
                    agent && (
                      <li key={keyOf(item)}>
                        <RequestRow
                          agent={agent}
                          item={item}
                          busy={busy}
                          clock={now}
                          current={item === open}
                          onOpen={() => {
                            setSent(undefined);
                            go({
                              page: "requests",
                              ...filter,
                              requestId: keyOf(item),
                            });
                          }}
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
          key={keyOf(open)}
          agent={face.get(open.agentId) as Agent}
          item={open}
          busy={busy}
          go={go}
          arrived={sent?.next === keyOf(open)}
          onAnswered={(choice) => answered(open, choice)}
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
  busy,
  clock,
  current,
  onOpen,
}: {
  agent: Agent;
  item: AgentItem;
  busy: boolean;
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
      <span className="agent-request-text">
        <Tooltip content={item.title} overflowOnly focusTarget={rowOf}>
          <strong>{item.title}</strong>
        </Tooltip>
        <small>
          {busy && item.group === "needs" && <StatusDot tone="attention" />}
          {busy && working && (
            <span className="agent-request-spin">
              <Spinner size={12} />
            </span>
          )}
          {busy ? requestLine(item) : `${stateWord(item)} · @${agent.handle}`}
        </small>
      </span>
      {busy ? (
        <>
          <span className="sr-only">@{agent.handle}</span>
          <time dateTime={item.at}>
            {working
              ? elapsed(item.at, clock).split(" ")[0]
              : compactAgo(item.at)}
          </time>
        </>
      ) : (
        <span className="agent-request-mark">
          <DesktopIcon name="ChevronRight" size={14} />
        </span>
      )}
    </button>
  );
}

function rowOf(name: HTMLElement) {
  return name.closest("button");
}

function stateWord(item: AgentItem) {
  return item.group === "recent" && item.unseen ? "Unread reply" : item.state;
}

function requestLine(item: AgentItem) {
  if (item.group === "needs")
    return item.state === "Question" && item.detail ? item.detail : item.state;
  return [stateWord(item), item.group === "working" ? item.detail : null]
    .filter(Boolean)
    .join(" · ");
}
