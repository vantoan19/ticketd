import { RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FailureState } from "@/components/ui/failure-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { StatusLabel } from "@/components/ui/status-label";
import { HarnessMark } from "@/features/chats/HarnessMark";
import type { HarnessStatus } from "@/features/chats/client";
import {
  useAgentChecks,
  type AgentChecks,
} from "@/features/settings/agent-checks";
import { CopyCommand } from "@/features/settings/CopyCommand";
import { agentLine } from "@/features/settings/agents";
import { SettingsLink } from "@/features/settings/layout/SettingsLink";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { sectionMeta } from "@/features/settings/settings-sections";
import { useSettingsState } from "@/features/settings/use-settings-state";
import { AgentUsageSummary } from "@/features/sync-status/AgentUsageSummary";
import { useAgentUsage } from "@/features/sync-status/agent-usage";

/** Settings › Agents: the agents on this computer. */
export function AgentsPage({ onOpen }: { onOpen: (id: string) => void }) {
  const { openPage } = useSettingsState();
  const { checks, checkAgain } = useAgentChecks();
  return (
    <SettingsPage {...sectionMeta("agents")}>
      <SettingsSection
        title="On this computer"
        actions={
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={checks.forcing}
            onClick={checkAgain}
          >
            <RefreshCw aria-hidden="true" />
            {checks.forcing ? "Refreshing…" : "Force refresh"}
          </Button>
        }
        caption={
          <>
            To let them use ticketd in their own terminal, see{" "}
            <SettingsLink onClick={() => openPage("agent-skills")}>
              Agent skills
            </SettingsLink>
            .
          </>
        }
      >
        <CheckedAgents
          checks={checks}
          checkAgain={checkAgain}
          onOpen={onOpen}
        />
      </SettingsSection>
    </SettingsPage>
  );
}

function AgentTile({
  id,
  markId,
  name,
  dim,
}: {
  id: string;
  markId?: string | undefined;
  name: string;
  dim: boolean;
}) {
  return (
    <SettingsRowTile>
      <HarnessMark
        harness={id}
        markId={markId}
        name={name}
        dim={dim}
        decorative
      />
    </SettingsRowTile>
  );
}

function CheckedAgents({
  checks,
  checkAgain,
  onOpen,
}: {
  checks: AgentChecks;
  checkAgain: () => void;
  onOpen: (id: string) => void;
}) {
  const usage = useAgentUsage(checks.harnesses, false);
  if (checks.phase === "failed" && checks.harnesses.length === 0)
    return (
      <FailureState
        size="inline"
        failure={checks.failure}
        onRetry={checkAgain}
      />
    );
  const first = checks.harnesses.length === 0;
  return (
    <SettingsList>
      {first ? (
        <div role="status" aria-label="Checking the agents">
          <SettingsRow leading={<SettingsRowTile>{null}</SettingsRowTile>}>
            <Skeleton className="h-2.5 w-30" />
            <Skeleton className="mt-2 h-2 w-50" />
          </SettingsRow>
        </div>
      ) : (
        <div role="list" aria-label="Agents">
          {checks.harnesses.map((agent) => (
            <AgentRow
              key={agent.id}
              agent={agent}
              usage={
                <AgentUsageSummary
                  agent={agent}
                  reading={usage.reading(agent)}
                  now={usage.now}
                />
              }
              onOpen={onOpen}
              onCheckAgain={checkAgain}
            />
          ))}
        </div>
      )}
      <SettingsListFooter>
        Each agent keeps its own sign-in. ticketd never sees your passwords or
        keys.
      </SettingsListFooter>
    </SettingsList>
  );
}

function AgentRow({
  agent,
  onOpen,
  onCheckAgain,
  usage,
}: {
  agent: HarnessStatus;
  onOpen: (id: string) => void;
  onCheckAgain: () => void;
  usage: React.ReactNode;
}) {
  const line = agentLine(agent);
  const description =
    agent.id === "codex" && agent.status === "not_signed_in"
      ? "Open Codex settings to sign in."
      : line.description;
  return (
    <SettingsRow
      role="listitem"
      leading={
        <AgentTile
          id={agent.id}
          markId={agent.mark_id}
          name={agent.name}
          dim={agent.status === "not_installed"}
        />
      }
      title={agent.name}
      description={
        <>
          {description}
          {agent.usable && (
            <>
              <br />
              {usage}
            </>
          )}
        </>
      }
      onOpen={() => onOpen(agent.id)}
      openLabel={`Open ${agent.name}`}
      trailing={
        <>
          <StatusLabel tone={line.tone} size="caption">
            {line.label}
          </StatusLabel>
          {agent.id !== "codex" &&
            agent.status === "not_signed_in" &&
            agent.command && (
              <CopyCommand command={agent.command} agent={agent.name} />
            )}
          {agent.status === "unknown" && (
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={onCheckAgain}
            >
              Check again
            </Button>
          )}
        </>
      }
    />
  );
}
