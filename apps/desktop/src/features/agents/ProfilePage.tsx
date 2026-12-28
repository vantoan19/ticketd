import { useId, useState, type KeyboardEvent } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  SegmentedTab,
  SegmentedTabList,
} from "@/components/ui/segmented-control";
import { AgentActivity } from "@/features/agents/AgentActivity";
import { AgentIdentity, AgentPage, AgentSwitch } from "./AgentPage";
import { ChangeHistory } from "@/features/agents/ChangeHistory";
import { useRevisions } from "@/features/agents/revisions";
import type { Agent } from "@/features/agents/client";
import { DeleteAgent } from "@/features/agents/DeleteAgent";
import { MemoryList } from "@/features/agents/MemoryList";
import { ProfileForm } from "@/features/agents/ProfileForm";
import {
  patchOf,
  profileOf,
  useProfileDraft,
} from "@/features/agents/profile-draft";
import {
  PROFILE_TABS,
  type OpenAgents,
  type ProfileTab,
} from "@/features/agents/route";
import { AgentSuggestions } from "@/features/agents/Suggestions";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import type { Project } from "@/lib/api/client";
import { useWrote } from "@/lib/workspace-reads";

const TAB_NAMES: Record<ProfileTab, string> = {
  profile: "Profile",
  access: "Access",
  memory: "Memory",
  suggestions: "Suggestions",
  activity: "Activity",
};

/** Profile and Access edit the same draft, so moving between them asks nothing. */
const edits = (tab: ProfileTab) => tab === "profile" || tab === "access";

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
  const wrote = useWrote();
  const panelId = useId();
  const catalog = useHarnessCatalog();
  const form = useProfileDraft(agent);
  const history = useRevisions(agent.id);
  const [reading, setReading] = useState(false);
  const [leaving, setLeaving] = useState<(() => void) | null>(null);
  const names = {
    agent: (id: string) => agents.find((item) => item.id === id)?.name ?? id,
    harness: (id: string) =>
      catalog.find((entry) => entry.id === id)?.name ?? id,
    projects,
  };
  /** Unsaved edits are only left behind when the person says so. */
  const leave = (then: () => void) =>
    form.dirty ? setLeaving(() => then) : then();
  const open = (next: ProfileTab) => {
    const show = () => go({ page: "profile", agentId: agent.id, tab: next });
    if (next === tab) return;
    if (edits(next)) show();
    else leave(show);
  };
  const overview = () =>
    leave(() => go({ page: "overview", agentId: agent.id }));
  const move = (event: KeyboardEvent<HTMLElement>) => {
    const at = PROFILE_TABS.indexOf(tab);
    const last = PROFILE_TABS.length - 1;
    const next = {
      ArrowRight: at === last ? 0 : at + 1,
      ArrowLeft: at === 0 ? last : at - 1,
      Home: 0,
      End: last,
    }[event.key];
    const found = next === undefined ? undefined : PROFILE_TABS[next];
    if (!found) return;
    event.preventDefault();
    event.currentTarget
      .querySelector<HTMLElement>(`[data-tab="${found}"]`)
      ?.focus();
    open(found);
  };

  return (
    <AgentPage
      label={`${agent.name} profile`}
      back={{ label: "Overview", onClick: overview }}
      title={
        <AgentSwitch
          label={agent.name}
          agents={agents}
          current={agent}
          onSwitch={(next) =>
            leave(() => go({ page: "profile", agentId: next.id, tab }))
          }
          onNew={() => leave(() => go({ page: "new" }))}
        />
      }
      actions={
        <>
          {/* Before History, which stays at the edge as drawn. */}
          <DeleteAgent
            agent={agent}
            onDeleted={() => {
              form.reset();
              go({ page: "directory" });
            }}
          />
          {edits(tab) && history.revisions.length > 0 && (
            <Button
              variant="ghost-foreground"
              size="control"
              onClick={() => setReading(true)}
            >
              <DesktopIcon name="RotateCcwClock" data-icon="inline-start" />
              History
            </Button>
          )}
        </>
      }
    >
      <AgentIdentity agent={agent} />
      <div className="agent-tabs">
        <SegmentedTabList
          aria-label="Agent settings"
          className="auto-cols-max"
          onKeyDown={move}
        >
          {PROFILE_TABS.map((id) => (
            <SegmentedTab
              key={id}
              data-tab={id}
              id={`${panelId}-${id}`}
              aria-controls={panelId}
              aria-selected={id === tab}
              tabIndex={id === tab ? 0 : -1}
              onClick={() => open(id)}
            >
              {TAB_NAMES[id]}
            </SegmentedTab>
          ))}
        </SegmentedTabList>
      </div>
      <div id={panelId} role="tabpanel" aria-labelledby={`${panelId}-${tab}`}>
        {/* Without it the History button would just be missing. */}
        {edits(tab) && history.failure && !reading && (
          <div className="agent-unread">
            <FailureAlert size="compact" failure={history.failure} />
          </div>
        )}
        {edits(tab) && (
          <ProfileForm
            agent={agent}
            agents={agents}
            form={form}
            section={tab === "access" ? "access" : "profile"}
            onCancel={overview}
          />
        )}
        {tab === "memory" && (
          <MemoryList
            agent={agent}
            projects={projects}
            onTeach={() => go({ page: "home", agentId: agent.id })}
          />
        )}
        {tab === "suggestions" && (
          <AgentSuggestions agentId={agent.id} names={names} />
        )}
        {tab === "activity" && <AgentActivity agent={agent} go={go} />}
      </div>
      {reading && (
        <ChangeHistory
          open
          onOpenChange={setReading}
          targetId={agent.id}
          history={history}
          current={{
            kind: "agent",
            agent_id: agent.id,
            changes: profileOf(agent),
          }}
          names={names}
          onReview={(changes) => form.set(patchOf(changes))}
          onRestored={() => void wrote()}
        />
      )}
      <DialogShell
        variant="centered"
        size="sm"
        open={leaving !== null}
        onOpenChange={(next) => !next && setLeaving(null)}
        title="Discard profile changes?"
        primaryLabel="Discard changes"
        primaryVariant="destructive"
        blockedReason={null}
        onSubmit={() => {
          form.reset();
          setLeaving(null);
          leaving?.();
        }}
      >
        <p>
          Your edits to {agent.name} haven’t been saved. Cancel to keep editing.
        </p>
      </DialogShell>
    </AgentPage>
  );
}
