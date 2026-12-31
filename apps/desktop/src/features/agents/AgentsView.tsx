import { useEffect, useState, type ReactNode } from "react";
import { EmptyState } from "@/components/ui/empty-state";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { ShellLeading } from "@/components/ui/list-header";
import { LoadingRows } from "@/components/ui/loading-rows";
import type { Agent } from "@/features/agents/client";
import { Directory } from "@/features/agents/Directory";
import { HomePane } from "@/features/agents/HomePane";
import { NewAgent } from "@/features/agents/NewAgent";
import { Overview } from "@/features/agents/Overview";
import { ProfilePage } from "@/features/agents/ProfilePage";
import { AgentPage } from "@/features/agents/AgentPage";
import { agentsRead, proposalsRead } from "@/features/agents/reads";
import { Requests } from "@/features/agents/Requests";
import type { AgentRoute, OpenAgents } from "@/features/agents/route";
import { Suggestions } from "@/features/agents/Suggestions";
import type { Project } from "@/lib/api/client";
import { useRead, useWrote } from "@/lib/workspace-reads";
import "@/features/chats/chats.css";
import "@/features/agents/agents.css";

/** Saved Agents: the directory, and one page for each thing an Agent has. */
export function AgentsView({
  projects,
  route: given,
  onRoute,
  onMissing,
  onOpenChats,
  onOpenAutomations,
  onPlanningAgent,
}: {
  projects?: readonly Project[] | undefined;
  /** Where the shell's history is. Kept here when nothing owns it. */
  route?: AgentRoute | undefined;
  onRoute?: ((route: AgentRoute) => void) | undefined;
  onMissing?: ((agentId: string) => void) | undefined;
  onOpenChats?: (() => void) | undefined;
  onOpenAutomations?: (() => void) | undefined;
  onPlanningAgent?: ((agent: Agent) => Promise<void>) | undefined;
}) {
  const [own, setOwn] = useState<AgentRoute>({ page: "directory" });
  const route = given ?? own;
  const go = onRoute ?? setOwn;
  const read = useRead(agentsRead, null);
  const { value: agents, failure, retry, status } = read;
  const agentId = "agentId" in route ? route.agentId : null;
  const missing =
    !!agentId &&
    !!agents &&
    !agents.some((agent) => agent.id === agentId) &&
    read.current;
  useEffect(() => {
    if (!missing) return;
    if (onMissing) onMissing(agentId);
    else go({ page: "directory" });
  }, [missing, agentId, go, onMissing]);

  // The page keeps its head while the list is read, or when it can't be.
  if (!agents)
    return (
      <section className="agent-page" aria-label="Agents">
        <header className="agent-bar">
          <ShellLeading navOnly />
          <DesktopIcon name="Bot" />
          <strong>Agents</strong>
        </header>
        <div className="agent-scroll q-scroll">
          {failure ? (
            <FailureState failure={failure} onRetry={() => void retry()} />
          ) : (
            <div className="agent-ledger">
              <LoadingRows kind="wide" count={4} />
            </div>
          )}
        </div>
      </section>
    );

  const found = (id: string, show: (agent: Agent) => ReactNode) => {
    const agent = agents.find((item) => item.id === id);
    if (agent) return show(agent);
    // A just-created Agent is in the next answer; a removed one never is.
    return status === "loading" ? null : (
      <EmptyState title="This Agent is no longer here" />
    );
  };

  switch (route.page) {
    case "directory":
      return <Directory agents={agents} go={go} onOpenChats={onOpenChats} />;
    case "new":
      return (
        <NewAgent
          projects={projects}
          go={go}
          onPlanningAgent={route.planning ? onPlanningAgent : undefined}
        />
      );
    case "suggestions":
      return <AllSuggestions agents={agents} projects={projects} go={go} />;
    case "requests":
      return <Requests agents={agents} route={route} go={go} />;
    case "home":
      return found(route.agentId, (agent) => (
        <HomePane key={agent.id} agent={agent} projects={projects} go={go} />
      ));
    case "overview":
      return found(route.agentId, (agent) => (
        <Overview
          key={agent.id}
          agent={agent}
          agents={agents}
          go={go}
          onOpenAutomations={onOpenAutomations}
        />
      ));
    case "profile":
      return found(route.agentId, (agent) => (
        <ProfilePage
          key={agent.id}
          agent={agent}
          agents={agents}
          tab={route.tab}
          projects={projects}
          go={go}
        />
      ));
  }
}

/** Every waiting suggestion, a new Agent's included: it has no profile to wait on. */
function AllSuggestions({
  agents,
  projects,
  go,
}: {
  agents: readonly Agent[];
  projects?: readonly Project[] | undefined;
  go: OpenAgents;
}) {
  const wrote = useWrote();
  const proposals = useRead(proposalsRead, null);
  return (
    <AgentPage
      label="Suggestions"
      back={{ label: "Agents", onClick: () => go({ page: "directory" }) }}
      title={<strong>Suggestions</strong>}
    >
      <Suggestions
        proposals={proposals.value ?? []}
        names={{
          agent: (id) => agents.find((item) => item.id === id)?.name ?? id,
          projects,
        }}
        onDecided={() => void wrote()}
      />
    </AgentPage>
  );
}
