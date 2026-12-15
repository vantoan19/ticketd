import { useContext, useEffect, useState } from "react";
import { Badge } from "@/components/ui/badge";
import { HarnessMark } from "@/features/chats/HarnessMark";
import type { HarnessStatus } from "@/features/chats/client";
import { useAgentChecks } from "@/features/settings/agent-checks";
import { agentLine, signInCommand } from "@/features/settings/agents";
import { agentPageId } from "@/features/settings/settings-sections";
import { useSettingsState } from "@/features/settings/use-settings-state";
import { ago } from "@/features/tickets/ticket-source";
import { agentSkillsClient, type AgentSkill } from "@/lib/api/agent-skills";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { useNow } from "@/lib/use-now";
import {
  formatUsageResetTime,
  useAgentUsage,
  type UsageReading,
  type UsageWindow,
} from "./agent-usage";
import {
  SyncStatusIndicator,
  SyncStatusProgress,
  SyncStatusUsageWindows,
} from "./SyncStatusParts";
import type { SyncStatusRow } from "./sync-status-model";

const STALE_AFTER_MS = 15 * 60_000;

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

function claudeWaitUntil(windows: readonly UsageWindow[]): number | null {
  // Claude reports account-wide Session and Weekly buckets as well as model buckets.
  const exhausted = windows.filter(
    ({ label, used_percent }) =>
      used_percent === 100 && (label === "Session" || label === "Weekly"),
  );
  let latest = 0;
  for (const window of exhausted) {
    if (window.resets_at === null) return null;
    latest = Math.max(latest, window.resets_at);
  }
  return latest > 0 ? latest * 1000 : null;
}

export function useAgentSyncRows(visible: boolean): SyncStatusRow[] {
  const { checks, checkAgain } = useAgentChecks({ readOnShow: false });
  const settings = useContext(SettingsNavigation);
  const { agentSkills, refreshIndicators } = useSettingsState();
  const usage = useAgentUsage(checks.harnesses, visible);
  const now = useNow();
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
    const windows =
      observed?.windows.filter(
        (window) => window.resets_at === null || window.resets_at * 1000 > now,
      ) ?? [];
    const stale =
      readAt !== null &&
      (now - readAt >= STALE_AFTER_MS ||
        (!!observed?.windows.length && !windows.length));
    const current = ready && !stale ? windows : [];
    const tightest = current.reduce<UsageWindow | undefined>(
      (most, window) =>
        !most || window.used_percent > most.used_percent ? window : most,
      undefined,
    );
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
    const isReading =
      reportsUsage &&
      agent.status === "ready" &&
      visible &&
      (!reading || reading.phase === "idle" || reading.phase === "reading");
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
      readAt === null ? null : ago(new Date(readAt).toISOString(), now);
    const usageDetail = usageStatus(
      reading,
      reportsUsage && agent.status === "ready",
      isReading,
      stale,
    );
    let caption = usageDetail;
    if (!reportsUsage && ready) caption = "Doesn’t report usage to ticketd";
    if (usageRead) {
      const lastRead = stale
        ? `Usage out of date · last read ${usageRead}`
        : `Usage read ${usageRead}`;
      caption = isReading
        ? `${lastRead} · Reading usage…`
        : reading?.answer !== observed
          ? `${lastRead} · Couldn’t refresh usage`
          : lastRead;
    }
    const waitUntil = exhaustedClaude ? claudeWaitUntil(current) : null;
    if (waitUntil !== null) {
      const { localTime } = formatUsageResetTime(waitUntil, now);
      const wait = `Chats wait until ${localTime}`;
      caption =
        isReading || reading?.answer !== observed
          ? `${wait} · ${caption.charAt(0).toLowerCase()}${caption.slice(1)}`
          : wait;
    }
    const rowNeedsAttention =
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
      ...(reportsUsage &&
        !isReading && {
          action: {
            label: `Refresh ${agent.name} usage`,
            onClick: () => usage.refresh(agent.id),
            disabled: agent.status !== "ready" || !ready,
          },
        }),
      card: {
        ...(plan && ready && { plan: <Badge size="sm">{plan}</Badge> }),
        status: cardStatus,
        description:
          skillFailure === agent.id
            ? "Could not update the ticketd skill. Try again."
            : description,
        children: current.length ? (
          <SyncStatusUsageWindows windows={current} now={now} />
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
  stale: boolean,
) {
  if (active) return "Reading usage…";
  if (stale) return "Usage out of date";
  if (!supportsUsage || reading?.answer?.state === "not_reported")
    return "Not reported";
  if (reading?.phase === "done") return "Usage unavailable";
  return "Not read yet";
}
