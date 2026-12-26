import { Tooltip } from "@/components/ui/tooltip";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { DesktopIconName } from "@/components/ui/desktop-icon";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert } from "@/components/ui/failure-alert";
import { StatusDot } from "@/components/ui/status-dot";
import type { Agent } from "@/features/agents/client";
import { agentHomeRead, agentWorkRead } from "@/features/agents/reads";
import type { OpenAgents } from "@/features/agents/route";
import type { AgentWork } from "@/lib/api/agent-work";
import { listTime } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { useRead } from "@/lib/workspace-reads";

type State = AgentWork["request"]["state"];

const GROUPS: { name: string; states: readonly State[] }[] = [
  { name: "Needs you", states: ["unconfirmed", "unanswered"] },
  { name: "Active", states: ["waiting", "working"] },
  { name: "Recent", states: ["answered", "stopped"] },
];

const SAID: Partial<Record<State, string>> = {
  waiting: "Waiting",
  working: "Working",
  unconfirmed: "Not confirmed",
  unanswered: "No reply",
  stopped: "Stopped",
};

const ICON: Record<AgentWork["source"]["kind"], DesktopIconName> = {
  document: "FileText",
  ticket: "Ticket",
  ticket_update: "Ticket",
  plan: "ListTodo",
  attachment: "File",
  artifact: "Box",
};

/** What one Agent was asked, and its own Chat. */
export function AgentActivity({ agent, go }: { agent: Agent; go: OpenAgents }) {
  const work = useRead(agentWorkRead, null);
  const home = useRead(agentHomeRead, agent.id);
  const now = useNow();
  if (!work.value)
    return work.failure ? (
      <FailureAlert size="compact" failure={work.failure} />
    ) : null;
  const asked = work.value.filter((item) => item.request.agent_id === agent.id);
  const chat = home.value?.chat_id;
  return (
    <div className="agent-activity">
      {chat && (
        <button
          type="button"
          className="agent-activity-row"
          onClick={() => go({ page: "home", agentId: agent.id })}
        >
          <DesktopIcon name="MessageSquare" />
          <span>
            <strong>Chat with {agent.name}</strong>
          </span>
        </button>
      )}
      {GROUPS.map(({ name, states }) => {
        const items = asked.filter((item) =>
          states.includes(item.request.state),
        );
        if (!items.length) return null;
        return (
          <section key={name} aria-label={name}>
            <h2>
              {name} <span>{items.length}</span>
            </h2>
            {items.map((item) => {
              const title = item.title ?? item.question;
              const said = SAID[item.request.state];
              return (
                <button
                  key={item.request.id}
                  type="button"
                  className="agent-activity-row"
                  onClick={() =>
                    go({
                      page: "requests",
                      agentId: agent.id,
                      requestId: item.request.id,
                    })
                  }
                >
                  <DesktopIcon name={ICON[item.source.kind]} />
                  <span>
                    <Tooltip content={title} overflowOnly>
                      <strong>{title}</strong>
                    </Tooltip>
                    <small>{item.question}</small>
                  </span>
                  {said && (
                    <em>
                      {name === "Needs you" && (
                        <StatusDot tone="attention" size={6} />
                      )}
                      {said}
                    </em>
                  )}
                  <time dateTime={item.asked_at}>
                    {listTime(item.asked_at, now)}
                  </time>
                </button>
              );
            })}
          </section>
        );
      })}
      {!asked.length && (
        <EmptyState
          size="inline"
          plain
          description={`No discussions yet. Mention @${agent.handle} in a Document to start one.`}
        />
      )}
    </div>
  );
}
