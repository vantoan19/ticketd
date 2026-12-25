import {
  SegmentedTab,
  SegmentedTabList,
} from "@/components/ui/segmented-control";
import { AgentIdentity, AgentPage, AgentSwitch } from "./AgentPage";
import { ChangeHistory } from "./ChangeHistory";
import type { Agent } from "@/features/agents/client";
import { MemoryList } from "@/features/agents/MemoryList";
import { ProfileForm } from "@/features/agents/ProfileForm";
import { proposalsRead } from "@/features/agents/reads";
import {
  PROFILE_TABS,
  type OpenAgents,
  type ProfileTab,
} from "@/features/agents/route";
import { Suggestions } from "@/features/agents/Suggestions";
import type { Project } from "@/lib/api/client";
import { useRead } from "@/lib/workspace-reads";

const TAB_NAMES: Record<ProfileTab, string> = {
  profile: "Profile",
  access: "Access",
  memory: "Memory",
  suggestions: "Suggestions",
  activity: "Activity",
};

/** One Agent's settings, a tab for each kind. */
export function ProfilePage({
  agent,
  agents,
  tab,
  projects,
  go,
}: {
  agent: Agent;
  agents: readonly Agent[];
  tab: ProfileTab;
  projects?: readonly Project[] | undefined;
  go: OpenAgents;
}) {
  const proposals = useRead(proposalsRead, null);
  const names = {
    agent: (id: string) => agents.find((item) => item.id === id)?.name ?? id,
  };
  return (
    <AgentPage
      label={`${agent.name} profile`}
      back={{
        label: "Overview",
        onClick: () => go({ page: "overview", agentId: agent.id }),
      }}
      title={
        <AgentSwitch
          label={agent.name}
          agents={agents}
          current={agent}
          onSwitch={(next) => go({ page: "profile", agentId: next.id, tab })}
        />
      }
    >
      <AgentIdentity agent={agent} />
      <div className="agent-tabs">
        <SegmentedTabList aria-label="Agent settings">
          {PROFILE_TABS.map((id) => (
            <SegmentedTab
              key={id}
              aria-selected={id === tab}
              onClick={() =>
                go({ page: "profile", agentId: agent.id, tab: id })
              }
            >
              {TAB_NAMES[id]}
            </SegmentedTab>
          ))}
        </SegmentedTabList>
      </div>
      <div role="tabpanel" aria-label={TAB_NAMES[tab]}>
        {tab === "profile" && <ProfileForm agent={agent} />}
        {tab === "memory" && (
          <MemoryList
            agentId={agent.id}
            name={agent.name}
            harness={agent.runs_with.harness}
            projects={projects}
          />
        )}
        {tab === "suggestions" && (
          <Suggestions
            proposals={(proposals.value ?? []).filter(
              ({ change }) =>
                change.kind === "agent" && change.agent_id === agent.id,
            )}
            names={names}
            onDecided={() => void proposals.retry()}
          />
        )}
        {tab === "activity" && (
          <ChangeHistory
            targetId={agent.id}
            names={names}
            onRestored={() => {}}
          />
        )}
      </div>
    </AgentPage>
  );
}
