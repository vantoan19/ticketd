import { RefreshCw } from "@/features/settings/icons";
import { useId, useRef, useState, type ReactNode } from "react";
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
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { SettingsPage } from "@/features/settings/layout/SettingsPage";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { sectionMeta } from "@/features/settings/settings-sections";
import { useSettingsState } from "@/features/settings/use-settings-state";
import { UsageButton, UsageDialog } from "@/features/sync-status/UsageDialog";
import { CodexAccountUsage } from "@/features/sync-status/AgentUsageSummary";
import { namedAccountAgent } from "@/features/settings/agent-checks";
import { useCodexOverview } from "@/features/settings/codex-overview";
import {
  tightestUsage,
  useAgentUsage,
  visibleUsageWindows,
} from "@/features/sync-status/agent-usage";
import "./agent-settings.css";

/** Settings › Chat apps: the programs on this computer that run Chats. */
export function AgentsPage({ onOpen }: { onOpen: (id: string) => void }) {
  const { openPage } = useSettingsState();
  const { checks, checkAgain } = useAgentChecks({ checkSignInOnFocus: true });
  return (
    <SettingsPage
      {...sectionMeta("agents")}
      lede="See which apps can run Chats on this computer."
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
  footer,
}: {
  checks: AgentChecks;
  checkAgain: () => void;
  onOpen: (id: string) => void;
  footer: ReactNode;
}) {
  const usage = useAgentUsage(checks.harnesses, false);
  const codex = useCodexOverview(checks.harnesses);
  const several = codex.accounts.length > 0;
  // "6 accounts · 1 signed out · 1 at its limit": every sign-in of the agent.
  function accountsLine(agent: HarnessStatus) {
    const version = agent.version ? ` · version ${agent.version}` : "";
    if (agent.id !== "codex") return `1 account${version}`;
    const all = [
      agent,
      ...codex.accounts.map(({ id }) => namedAccountAgent(id, codex.profiles)),
    ];
    const signedOut = all.filter(
      (account) => account?.status === "not_signed_in",
    ).length;
    const atLimit = all.filter(
      (account) =>
        account &&
        tightestUsage(visibleUsageWindows(usage.reading(account), usage.now))
          ?.used_percent === 100,
    ).length;
    return [
      `${all.length} accounts`,
      signedOut > 0 && `${signedOut} signed out`,
      atLimit > 0 && `${atLimit} at its limit`,
    ]
      .filter(Boolean)
      .join(" · ");
  }
  const chosen =
    codex.defaultId && namedAccountAgent(codex.defaultId, codex.profiles);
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
        <WaitingGate when={waiting} label="Checking the Chat apps">
          <SettingsRow
            leading={
              <SettingsRowTile>
                <Skeleton className="size-4" />
              </SettingsRowTile>
            }
          >
            <Skeleton className="h-2.5 w-30" />
            <Skeleton className="mt-2 h-2 w-50" />
          </SettingsRow>
        </WaitingGate>
      ) : (
        <div role="list" aria-label="Chat apps">
          {checks.harnesses.map((agent) => {
            // New Chats use the default account, so the row is judged by it.
            const account = agent.id === "codex" ? chosen : undefined;
            const shown = account
              ? {
                  ...agent,
                  status: account.status,
                  usable: account.usable,
                  word: account.word,
                }
              : agent;
            return (
              <AgentRow
                key={agent.id}
                agent={shown}
                {...(several && { accounts: accountsLine(agent) })}
                usage={
                  shown.usable &&
                  agent.supports_usage &&
                  (account ? (
                    <DefaultAccountUsage
                      system={agent}
                      account={account}
                      accounts={codex.accounts}
                      usage={usage}
                    />
                  ) : (
                    <UsageButton agent={agent} usage={usage} />
                  ))
                }
                onOpen={onOpen}
                onCheckAgain={checkAgain}
              />
            );
          })}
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
  accounts,
}: {
  accounts?: string | undefined;
  agent: HarnessStatus;
  onOpen: (id: string) => void;
  onCheckAgain: () => void;
  usage: ReactNode;
}) {
  const line = agentLine(agent);
  const description =
    accounts && agent.status === "ready"
      ? accounts
      : agent.id === "codex" && agent.status === "not_signed_in"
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

/** Codex's row shows what is left on the account new Chats use. */
function DefaultAccountUsage({
  system,
  account,
  accounts,
  usage,
}: {
  system: HarnessStatus;
  account: HarnessStatus & { account_id: string };
  accounts: Parameters<typeof UsageDialog>[0]["accounts"];
  usage: ReturnType<typeof useAgentUsage>;
}) {
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const [view, setView] = useState<string | null>(null);
  return (
    <>
      <Button
        type="button"
        size="compact-wrap"
        variant="ghost"
        ref={button}
        aria-describedby={id}
        aria-label={`View usage for ${system.name}`}
        onClick={() => setView(account.account_id)}
      >
        <span id={id} className="contents">
          <CodexAccountUsage agent={account} usage={usage} meter="inline" />
        </span>
      </Button>
      {view && (
        <UsageDialog
          returnFocus={button}
          view={view}
          onView={setView}
          system={system}
          {...(accounts && { accounts })}
          usage={usage}
        />
      )}
    </>
  );
}
