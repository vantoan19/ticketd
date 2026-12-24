import { RefreshCw } from "@/features/settings/icons";
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { FailureState } from "@/components/ui/failure-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { StatusLabel } from "@/components/ui/status-label";
import { WaitingGate } from "@/components/ui/waiting";
import { useWaitingDelay } from "@/lib/waiting";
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
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { sectionMeta } from "@/features/settings/settings-sections";
import { useSettingsState } from "@/features/settings/use-settings-state";
import { UsageButton } from "@/features/sync-status/UsageDialog";
import { useAgentUsage } from "@/features/sync-status/agent-usage";
import "./agent-settings.css";

/** Settings › Agents: the agents on this computer. */
export function AgentsPage({ onOpen }: { onOpen: (id: string) => void }) {
  const { openPage } = useSettingsState();
  const { checks, checkAgain } = useAgentChecks({ checkSignInOnFocus: true });
  return (
    <SettingsPage
      {...sectionMeta("agents")}
      lede="See which agents can run Chats on this computer."
    >
      <SettingsSection
        title="On this computer"
        actions={
          <Button
            type="button"
            variant="ghost"
            size="quiet"
            disabled={checks.forcing}
            onClick={checkAgain}
          >
            <RefreshCw aria-hidden="true" />
            {checks.forcing ? "Refreshing…" : "Force refresh"}
          </Button>
        }
      >
        <CheckedAgents
          checks={checks}
          checkAgain={checkAgain}
          onOpen={onOpen}
          footer={
            <>
              To use ticketd from an agent’s terminal, see{" "}
              <SettingsLink onClick={() => openPage("agent-skills")}>
                Agent skills
              </SettingsLink>
              .
            </>
          }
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
    <span className="agent-mark-frameless" aria-hidden="true">
      <HarnessMark
        harness={id}
        markId={markId}
        name={name}
        dim={dim}
        decorative
      />
    </span>
  );
}

function CheckedAgents({
  checks,
  checkAgain,
  onOpen,
  footer,
}: {
  checks: AgentChecks;
  checkAgain: () => void;
  onOpen: (id: string) => void;
  footer: ReactNode;
}) {
  const usage = useAgentUsage(checks.harnesses, false);
  const first = checks.harnesses.length === 0;
  const waiting = useWaitingDelay(first && checks.phase !== "failed");
  return (
    <SettingsList footerTone="recessed">
      {first && checks.phase === "failed" ? (
        <FailureState
          size="inline"
          className="mx-4 my-2"
          failure={checks.failure}
          onRetry={checkAgain}
        />
      ) : first ? (
        <WaitingGate when={waiting} label="Checking the agents">
          <SettingsRow
            leading={
              <span className="agent-mark-frameless" aria-hidden="true">
                <Skeleton className="size-5" />
              </span>
            }
          >
            <Skeleton className="h-2.5 w-30" />
            <Skeleton className="mt-2 h-2 w-50" />
          </SettingsRow>
        </WaitingGate>
      ) : (
        <div role="list" aria-label="Agents">
          {checks.harnesses.map((agent) => (
            <AgentRow
              key={agent.id}
              agent={agent}
              usage={
                agent.usable &&
                agent.supports_usage && (
                  <UsageButton agent={agent} usage={usage} />
                )
              }
              onOpen={onOpen}
              onCheckAgain={checkAgain}
            />
          ))}
        </div>
      )}
      <SettingsListFooter>{footer}</SettingsListFooter>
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
  usage: ReactNode;
}) {
  const line = agentLine(agent);
  const description =
    agent.id === "codex" && agent.status === "not_signed_in"
      ? "Open Codex settings to sign in."
      : agent.id === "codex" && agent.status === "ready"
        ? "System login"
        : line.description;
  return (
    <SettingsRow
      className="agent-overview-row"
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
      description={description}
      detail={usage}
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
