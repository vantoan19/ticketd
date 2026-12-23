import { useCallback, useEffect, useRef, useState } from "react";
import { Bot, Lightbulb, SquarePen } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Item } from "@/components/ui/item";
import { PaneHeader } from "@/components/ui/list-header";
import { ChangeHistory } from "@/features/agents/ChangeHistory";
import {
  proposalsClient,
  type Proposal,
} from "@/features/agents/proposals-client";
import { Suggestions } from "@/features/agents/Suggestions";
import { AgentMark } from "@/features/agents/AgentMark";
import { agentsClient, type Agent } from "@/features/agents/client";
import { HomePane } from "@/features/agents/HomePane";
import { NewAgent } from "@/features/agents/NewAgent";
import { ProfileForm } from "@/features/agents/ProfileForm";
import { useNarrowPane } from "@/features/tickets/useNarrowPane";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { Project } from "@/lib/api/client";
import { useOnWorkspaceChange } from "@/lib/workspace-change";
import "@/features/chats/chats.css";
import "@/features/automations/automations.css";
import "@/features/agents/agents.css";

/** The list pane's 300px plus the detail pane's 480px, as in Chats. */
const STACK_MIN_WIDTH = 780;

type Open =
  | { kind: "new" }
  | { kind: "suggestions" }
  | { kind: "home" | "profile"; id: string }
  | null;

/** The person's saved Agents: a short list, each with its Home Chat and profile. */
export function AgentsView({
  projects,
}: {
  projects?: readonly Project[] | undefined;
}) {
  const [agents, setAgents] = useState<Agent[] | null>(null);
  const [open, setOpen] = useState<Open>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const single = useNarrowPane(root, STACK_MIN_WIDTH);
  const [proposals, setProposals] = useState<Proposal[]>([]);
  /** Bumped by a restore, so the open form starts over from what is saved. */
  const [restores, setRestores] = useState(0);

  const load = useCallback(() => {
    proposalsClient
      .list()
      .then(setProposals, (error: unknown) =>
        setFailure(describeFailure(error, "list the suggestions")),
      );
    agentsClient.list().then(
      (found) => {
        setFailure(null);
        setAgents(found);
      },
      (error: unknown) => setFailure(describeFailure(error, "list the Agents")),
    );
  }, []);
  useEffect(load, [load]);
  useOnWorkspaceChange(load);

  const agent =
    open && open.kind !== "new" && open.kind !== "suggestions"
      ? agents?.find((item) => item.id === open.id)
      : undefined;
  const showing =
    open?.kind === "new" || open?.kind === "suggestions" || agent !== undefined;
  const names = {
    agent: (id: string) => agents?.find((item) => item.id === id)?.name ?? id,
  };
  const list = (
    <section className="ticket-list chat-pane agent-list" aria-label="Agents">
      <div className="auto-list-head">
        <PaneHeader
          title="Agents"
          count={agents && <Count>{agents.length}</Count>}
          actions={
            <IconButton
              label="New Agent"
              onClick={() => setOpen({ kind: "new" })}
            >
              <SquarePen aria-hidden />
            </IconButton>
          }
        />
      </div>
      {failure && (
        <FailureAlert size="compact" failure={failure} onRetry={load} />
      )}
      {proposals.length > 0 && (
        <Button
          variant="ghost"
          size="sm"
          onClick={() => setOpen({ kind: "suggestions" })}
        >
          <Lightbulb data-icon="inline-start" aria-hidden />
          {proposals.length === 1
            ? "1 suggestion"
            : `${proposals.length} suggestions`}
        </Button>
      )}
      {agents?.length === 0 && (
        <EmptyState
          icon={<Bot />}
          title="No Agents yet"
          description="An Agent keeps a name, instructions and preferences across your Chats."
        />
      )}
      <ul className="chat-rows" aria-label="Saved Agents">
        {agents?.map((item) => (
          <li key={item.id}>
            <Item asChild variant="navigator">
              <button
                type="button"
                className="agent-row"
                aria-current={item.id === agent?.id ? "true" : undefined}
                onClick={() => setOpen({ kind: "home", id: item.id })}
              >
                <AgentMark agent={item} />
                <span className="agent-row-name">{item.name}</span>
                <span className="agent-row-sub">
                  @{item.handle}
                  {item.description && ` · ${item.description}`}
                </span>
              </button>
            </Item>
          </li>
        ))}
      </ul>
    </section>
  );

  let detail = (
    <EmptyState size="hint" description="Open an Agent, or make a new one." />
  );
  if (open?.kind === "new")
    detail = (
      <NewAgent
        single={single}
        projects={projects}
        onSaved={(saved) => {
          setAgents((current) => [...(current ?? []), saved.agent]);
          setOpen({ kind: "profile", id: saved.agent.id });
          load();
        }}
        onBack={() => setOpen(null)}
      />
    );
  else if (open?.kind === "suggestions")
    detail = (
      <Suggestions
        proposals={proposals}
        names={names}
        onDecided={load}
        onBack={() => setOpen(null)}
      />
    );
  else if (agent && open?.kind === "profile")
    detail = (
      <ProfileForm
        key={`${agent.id}:${restores}`}
        agent={agent}
        projects={projects}
        onSaved={load}
        onBack={() => setOpen({ kind: "home", id: agent.id })}
      >
        <ChangeHistory
          targetId={agent.id}
          names={names}
          onRestored={() => {
            agentsClient.list().then((found) => {
              setAgents(found);
              setRestores((count) => count + 1);
            }, load);
          }}
        />
      </ProfileForm>
    );
  else if (agent)
    detail = (
      <HomePane
        key={agent.id}
        agent={agent}
        single={single}
        projects={projects}
        onProfile={() => setOpen({ kind: "profile", id: agent.id })}
        onBack={() => setOpen(null)}
      />
    );

  return (
    <div
      ref={root}
      className="agents-view"
      data-single={single ? (showing ? "detail" : "list") : undefined}
    >
      {list}
      <div className="agents-detail">{detail}</div>
    </div>
  );
}
