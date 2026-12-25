import { useContext, useEffect, useState, useSyncExternalStore } from "react";
import { Badge } from "@/components/ui/badge";
import { HarnessMark } from "@/features/chats/HarnessMark";
import {
  useChatClient,
  type CodexAccount,
  type HarnessStatus,
} from "@/features/chats/client";
import {
  harnessTargetKey,
  namedAccountAgent,
  useAgentChecks,
  useHarnessStore,
  useTrackedCodexAccounts,
} from "@/features/chats/harness-store";
import { CodexAccountUsage } from "./AgentUsageSummary";
import { agentLine, signInCommand } from "@/features/settings/agents";
import { agentPageId } from "@/features/settings/settings-sections";
import { useSettingsState } from "@/features/settings/use-settings-state";
import { ago } from "@/features/tickets/ticket-source";
import { agentSkillsClient, type AgentSkill } from "@/lib/api/agent-skills";
import { SettingsNavigation } from "@/lib/settings-navigation";
import {
  USAGE_FRESH_MS,
  tightestUsage,
  useAgentUsage,
  useUsageOnline,
  visibleUsageWindows,
  type UsageReading,
} from "./agent-usage";
import {
  SyncStatusIndicator,
  SyncStatusProgress,
  SyncStatusUsageWindows,
} from "./SyncStatusParts";
import type { SyncStatusRow } from "./sync-status-model";

type SkillLine = {
  value: string;
  status?: string;
  fix?: string;
  install?: true;
};

const skills: Record<NonNullable<AgentSkill["state"]>, SkillLine> = {
  installed: { value: "Up to date" },
  newer: { value: "Newer than this app" },
  update_available: {
    value: "Older than this app",
    status: "Skill out of date",
    fix: "Update skill",
    install: true,
  },
  not_installed: {
    value: "Not installed",
    status: "Skill missing",
    fix: "Install skill",
    install: true,
  },
  edited: {
    value: "Edited",
    status: "Skill needs review",
    fix: "Review skill",
  },
  other: {
    value: "Different copy",
    status: "Skill needs review",
    fix: "Review skill",
  },
  not_a_file: {
    value: "Cannot be read",
    status: "Skill needs review",
    fix: "Review skill",
  },
};

function setupFix(agent: HarnessStatus, signedOut: boolean) {
  if (signedOut) return { label: "Sign in", kind: "settings" } as const;
  switch (agent.status) {
    case "not_installed":
      return { label: `Install ${agent.name}`, kind: "settings" } as const;
    case "incompatible":
      return { label: `Update ${agent.name}`, kind: "settings" } as const;
    case "unknown":
      return { label: "Check again", kind: "recheck" } as const;
    case "unavailable":
      return { label: "Open Settings", kind: "settings" } as const;
    default:
      return undefined;
  }
}

export function useAgentSyncRows(visible: boolean): SyncStatusRow[] {
  const { checks, checkAgain } = useAgentChecks({ readOnShow: false });
  const store = useHarnessStore();
  const targets = useSyncExternalStore(store.subscribe, store.getTargets);
  const client = useChatClient();
  const [profiles, setProfiles] = useState<CodexAccount[]>([]);
  useEffect(() => {
    if (!visible) return;
    let current = true;
    void client.codexAccounts().then(
      (accounts) => {
        if (current) setProfiles(accounts);
      },
      () => {
        if (current) setProfiles([]);
      },
    );
    return () => {
      current = false;
    };
  }, [client, visible]);
  const profileReadiness = useTrackedCodexAccounts(
    visible ? profiles.map(({ id }) => id) : [],
  );
  const settings = useContext(SettingsNavigation);
  const { agentSkills, refreshIndicators } = useSettingsState();
  const usage = useAgentUsage(checks.harnesses, visible);
  const { now } = usage;
  const online = useUsageOnline();
  const [installing, setInstalling] = useState<string | null>(null);
  const [skillFailure, setSkillFailure] = useState<string | null>(null);
  useEffect(() => {
    if (visible) refreshIndicators("agent-skills");
  }, [visible, refreshIndicators]);

  async function install(id: string) {
    if (installing) return;
    setInstalling(id);
    setSkillFailure(null);
    try {
      await agentSkillsClient.install(id, false);
      refreshIndicators("agent-skills");
    } catch {
      setSkillFailure(id);
    } finally {
      setInstalling(null);
    }
  }

  return checks.harnesses.map((agent) => {
    const openAgent = () => settings?.(agentPageId(agent.id));
    const reportsUsage = !!agent.supports_usage;
    const reading = usage.reading(agent);
    const observed = reading?.observation;
    const account = reading?.answer?.account ?? observed?.account;
    const plan = reading?.answer?.plan ?? observed?.plan;
    const signedOut =
      agent.status === "not_signed_in" ||
      reading?.answer?.state === "signed_out";
    const ready = agent.usable && !signedOut;
    const skill = agentSkills?.find((entry) => entry.id === agent.id);
    const skillStatus: SkillLine | undefined = skill?.state
      ? skills[skill.state]
      : skill
        ? {
            value: "Couldn’t check",
            status: "Skill needs review",
            fix: "Review skill",
          }
        : undefined;
    const readAt = observed?.read_at != null ? observed.read_at * 1000 : null;
    const current = ready ? visibleUsageWindows(reading, now) : [];
    const stale = readAt !== null && now - readAt >= USAGE_FRESH_MS;
    const tightest = tightestUsage(current);
    const used = tightest?.used_percent;
    const reached = used === 100;
    const exhaustedClaude = reached && agent.id === "claude-code";
    const readiness = agentLine(agent);
    const readinessFix = setupFix(agent, signedOut);
    const signIn = signedOut ? signInCommand(agent) : null;
    const description = signedOut
      ? signIn && (
          <>
            Run <code className="font-mono">{signIn}</code> in a terminal to
            sign in.
          </>
        )
      : !ready ||
          agent.status === "not_subscription" ||
          agent.status === "sign_in_unknown"
        ? readiness.description
        : undefined;
    const needsSkill = ready && !!skillStatus?.fix;
    const target = targets.get(harnessTargetKey(agent.id));
    const isReading =
      reportsUsage &&
      agent.status === "ready" &&
      visible &&
      (checks.forcing ||
        Boolean(target?.refreshing) ||
        !reading ||
        reading.phase === "idle" ||
        reading.phase === "reading");
    const status = signedOut
      ? "Signed out"
      : !ready || agent.status === "sign_in_unknown"
        ? readiness.label
        : reached
          ? "Limit reached"
          : needsSkill
            ? skillStatus.status
            : undefined;
    const usageRead =
      readAt === null || current.length === 0
        ? null
        : ago(new Date(readAt).toISOString(), now);
    const usageDetail = usageStatus(
      reading,
      reportsUsage && agent.status === "ready",
      isReading,
      !online,
    );
    let caption = usageDetail;
    if (usageRead) {
      const lastRead = stale
        ? `Last read ${usageRead}`
        : `Usage read ${usageRead}`;
      caption = isReading
        ? `${lastRead} · Reading usage…`
        : reading?.answer !== observed
          ? `${lastRead} · ${online ? "Couldn’t refresh usage" : "Offline"}`
          : lastRead;
    }
    const namedProfiles = agent.id === "codex" ? profiles : [];
    const namedNeedsAttention = namedProfiles.some(({ id }) => {
      const profile = namedAccountAgent(id, profileReadiness);
      return (
        profile?.status === "not_signed_in" ||
        (profile &&
          visibleUsageWindows(usage.reading(profile), now).some(
            ({ used_percent }) => used_percent >= 80,
          ))
      );
    });
    const rowNeedsAttention =
      namedNeedsAttention ||
      signedOut ||
      needsSkill ||
      (!ready && readiness.tone === "attention") ||
      (used !== undefined && used >= 80);
    const cardStatus = status ? (
      <SyncStatusIndicator tone={rowNeedsAttention ? "attention" : undefined}>
        {status}
        {ready &&
          reportsUsage &&
          caption !== "Not read yet" &&
          ` · ${caption.charAt(0).toLowerCase()}${caption.slice(1)}`}
      </SyncStatusIndicator>
    ) : (
      caption
    );
    const settingsPage =
      agent.status === "not_installed" ? () => settings?.("agents") : openAgent;

    return {
      id: `agent-${agent.id}`,
      name: agent.name,
      icon: (
        <HarnessMark
          harness={agent.id}
          markId={agent.sync_status_mark_id ?? agent.mark_id}
          name={agent.name}
          decorative
        />
      ),
      detail:
        status ??
        (tightest ? (
          <SyncStatusProgress
            label={`${agent.name} usage`}
            percent={tightest.used_percent}
            compact
          />
        ) : (
          usageDetail
        )),
      ...(rowNeedsAttention && {
        urgency: "attention",
        ...(status && { tone: "attention" }),
      }),
      card: {
        ...(plan && ready && { plan: <Badge size="sm">{plan}</Badge> }),
        status: cardStatus,
        description:
          skillFailure === agent.id
            ? "Could not update the ticketd skill. Try again."
            : description,
        children:
          current.length || namedProfiles.length ? (
            <div className="flex flex-col gap-2">
              {current.length > 0 && (
                <div className="flex min-w-0 flex-col gap-1">
                  {namedProfiles.length > 0 && (
                    <span className="font-medium">System login</span>
                  )}
                  <SyncStatusUsageWindows
                    windows={current}
                    now={now}
                    showRemaining={agent.id === "codex"}
                  />
                </div>
              )}
              {namedProfiles.map(({ id, name }) => {
                const profile = namedAccountAgent(id, profileReadiness);
                const reading = profile ? usage.reading(profile) : undefined;
                const windows = visibleUsageWindows(reading, now);
                const readAt = reading?.observation?.read_at;
                const readAge =
                  readAt != null
                    ? ago(new Date(readAt * 1000).toISOString(), now)
                    : null;
                const old =
                  readAt != null && now - readAt * 1000 >= USAGE_FRESH_MS;
                return (
                  <div key={id} className="flex min-w-0 flex-col gap-1">
                    <span className="font-medium wrap-anywhere">{name}</span>
                    {windows.length > 0 ? (
                      <>
                        <span className="text-muted-foreground">
                          {old ? "Last read" : "Read"} {readAge}
                          {!online
                            ? " · Offline"
                            : reading?.answer !== reading?.observation &&
                              " · Couldn’t refresh usage"}
                        </span>
                        <SyncStatusUsageWindows
                          windows={windows}
                          now={now}
                          showRemaining
                        />
                      </>
                    ) : (
                      <CodexAccountUsage agent={profile} usage={usage} />
                    )}
                  </div>
                );
              })}
            </div>
          ) : undefined,
        facts: [
          ...(account && ready ? [{ label: "Account", value: account }] : []),
          ...(!reportsUsage && (ready || signedOut)
            ? [
                {
                  label: "Signed in",
                  value: signedOut
                    ? "No"
                    : agent.status === "sign_in_unknown"
                      ? "Checked when a Chat starts"
                      : "Yes",
                },
              ]
            : []),
          ...(skill && (!exhaustedClaude || needsSkill)
            ? [
                {
                  label: "ticketd skill",
                  value: skillStatus?.value ?? "Couldn’t check",
                },
              ]
            : []),
        ],
        ...(readinessFix && {
          primary: {
            label: readinessFix.label,
            onClick:
              readinessFix.kind === "recheck" ? checkAgain : settingsPage,
            closeOnSelect: readinessFix.kind === "settings",
          },
        }),
        ...(needsSkill &&
          skillStatus.fix && {
            primary: {
              label: skillStatus.fix,
              onClick: skillStatus.install
                ? () => void install(agent.id)
                : () => settings?.("agent-skills"),
              busy: installing === agent.id,
              closeOnSelect: !skillStatus.install,
            },
          }),
        links: [{ label: "Settings", onClick: settingsPage }],
      },
    };
  });
}

function usageStatus(
  reading: UsageReading | undefined,
  supportsUsage: boolean,
  active: boolean,
  offline: boolean,
) {
  if (active) return "Reading usage…";
  if (!supportsUsage || reading?.answer?.state === "not_reported")
    return "Not reported";
  if (reading?.answer?.state === "reported") return "No current usage reading";
  if (reading?.phase === "done")
    return offline ? "Offline" : "Couldn’t check usage";
  return "Not read yet";
}
