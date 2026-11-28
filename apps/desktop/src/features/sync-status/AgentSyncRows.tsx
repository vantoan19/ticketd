import { useContext, useEffect, useState } from "react";
import { SquareTerminal } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { StatusDot } from "@/components/ui/status-dot";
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
  useAgentUsage,
  type UsageReading,
  type UsageWindow,
} from "./agent-usage";
import { SyncStatusIndicator, SyncStatusProgress } from "./SyncStatusParts";
import type { SyncStatusRow } from "./sync-status-model";

const STALE_AFTER_MS = 15 * 60_000;
const ANTIGRAVITY = "antigravity";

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
  if (signedOut) return "Sign in";
  switch (agent.status) {
    case "not_installed":
      return `Install ${agent.name}`;
    case "incompatible":
      return `Update ${agent.name}`;
    case "unknown":
      return "Check again";
    case "unavailable":
      return "Open Settings";
    default:
      return undefined;
  }
}

function usageBinding(agent: HarnessStatus | undefined) {
  return agent?.status === "ready"
    ? JSON.stringify([agent.id, agent.version, agent.path])
    : null;
}

export function useAgentSyncRows(visible: boolean): SyncStatusRow[] {
  const { checks, checkAgain } = useAgentChecks({ readOnShow: false });
  const settings = useContext(SettingsNavigation);
  const { agentSkills, refreshIndicators } = useSettingsState();
  const codex = useAgentUsage(
    "codex",
    usageBinding(checks.harnesses.find((agent) => agent.id === "codex")),
    visible,
  );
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
    const antigravity = agent.id === ANTIGRAVITY;
    const meter = agent.id === "codex" ? codex : null;
    const reported =
      meter?.reading.phase === "done" ? meter.reading.usage : null;
    const signedOut =
      agent.status === "not_signed_in" || reported?.state === "signed_out";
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
    const readAt = reported?.read_at != null ? reported.read_at * 1000 : null;
    const windows =
      reported?.windows.filter(
        (window) => window.resets_at === null || window.resets_at * 1000 > now,
      ) ?? [];
    const stale =
      readAt !== null &&
      (now - readAt >= STALE_AFTER_MS ||
        (!!reported?.windows.length && !windows.length));
    const current = ready && !stale ? windows : [];
    const tightest = current.reduce<UsageWindow | undefined>(
      (most, window) =>
        !most || window.used_percent > most.used_percent ? window : most,
      undefined,
    );
    const used = tightest?.used_percent;
    const reached = used === 100;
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
      : !ready || agent.status === "not_subscription"
        ? readiness.description
        : undefined;
    const needsSkill = ready && !!skillStatus?.fix;
    const reading =
      ready &&
      meter &&
      (meter.reading.phase === "reading" ||
        (meter.reading.phase === "idle" && visible));
    const status = signedOut
      ? "Signed out"
      : !ready
        ? readiness.label
        : reached
          ? "Limit reached"
          : needsSkill
            ? skillStatus.status
            : undefined;
    const usageRead =
      readAt === null ? null : ago(new Date(readAt).toISOString(), now);
    const usageDetail = usageStatus(
      meter?.reading,
      agent.status === "ready",
      !!reading,
      !!stale,
    );
    let caption = usageDetail;
    if (antigravity && ready) caption = "Doesn’t report usage to ticketd";
    if (usageRead) {
      caption = stale
        ? `Usage out of date · last read ${usageRead}`
        : `Usage read ${usageRead}`;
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
          meter &&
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
      icon: antigravity ? (
        <SquareTerminal aria-hidden="true" />
      ) : (
        <HarnessMark
          harness={agent.id}
          markId={agent.mark_id}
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
      ...(meter && {
        action: {
          label: `Refresh ${agent.name} usage`,
          onClick: meter.refresh,
          disabled: agent.status !== "ready" || !ready || !!reading,
        },
      }),
      card: {
        ...(reported?.plan &&
          ready && {
            plan: <Badge size="sm">{reported.plan}</Badge>,
          }),
        status: cardStatus,
        description:
          skillFailure === agent.id
            ? "Could not update the ticketd skill. Try again."
            : description,
        children: current.length ? (
          <UsageWindows windows={current} now={now} />
        ) : undefined,
        facts: [
          ...(reported?.account && ready
            ? [{ label: "Account", value: reported.account }]
            : []),
          ...(antigravity && (ready || signedOut)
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
          ...(skill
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
            label: readinessFix,
            onClick: readinessFix === "Check again" ? checkAgain : settingsPage,
            closeOnSelect: readinessFix !== "Check again",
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
  if (
    !reading ||
    !supportsUsage ||
    (reading.phase === "done" && reading.usage.state === "not_reported")
  )
    return "Not reported";
  if (reading.phase === "unavailable" || reading.phase === "done")
    return "Usage unavailable";
  return "Not read yet";
}

function UsageWindows({
  windows,
  now,
}: {
  windows: UsageWindow[];
  now: number;
}) {
  return (
    <div className="sync-status-usage-windows">
      {windows.map((window, index) => {
        const reset =
          window.resets_at === null
            ? null
            : resetTime(window.resets_at * 1000, now);
        return (
          <div
            className="sync-status-usage-window"
            key={`${window.label}-${index}`}
          >
            <div className="sync-status-usage-window-label">
              <span>
                {window.label}
                {reset && (
                  <span className="sync-status-usage-reset"> {reset}</span>
                )}
              </span>
              <span className="sync-status-percent" aria-hidden="true">
                {window.used_percent >= 80 && <StatusDot tone="attention" />}
                {window.used_percent}%
              </span>
            </div>
            <SyncStatusProgress
              label={window.label}
              percent={window.used_percent}
            />
          </div>
        );
      })}
    </div>
  );
}

function resetTime(reset: number, now: number) {
  const minutes = Math.max(1, Math.ceil((reset - now) / 60_000));
  const hours = Math.floor(minutes / 60);
  if (hours < 1) return `resets in ${minutes} min`;
  if (hours < 6)
    return `resets in ${hours} h ${String(minutes % 60).padStart(2, "0")} min`;
  const time = new Date(reset);
  const clock = new Intl.DateTimeFormat(undefined, {
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).format(time);
  return time.toDateString() === new Date(now).toDateString()
    ? `resets at ${clock}`
    : `resets ${new Intl.DateTimeFormat(undefined, { weekday: "short" }).format(time)} ${clock}`;
}
