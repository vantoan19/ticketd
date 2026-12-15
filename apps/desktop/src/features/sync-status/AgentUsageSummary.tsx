import { StatusLabel } from "@/components/ui/status-label";
import type { HarnessStatus } from "@/features/chats/client";
import {
  useAgentChecks,
  useTrackedCodexAccounts,
} from "@/features/settings/agent-checks";
import { agentLine } from "@/features/settings/agents";
import { ago } from "@/features/tickets/ticket-source";
import {
  formatUsageResetTime,
  tightestUsage,
  USAGE_FRESH_MS,
  useAgentUsage,
  useUsageOnline,
  visibleUsageWindows,
  type UsageReading,
} from "./agent-usage";

export function ChatUsageProblem({
  harnessId,
  accountId,
  model,
}: {
  harnessId: string;
  accountId?: string | undefined;
  model: string | null;
}) {
  const { checks } = useAgentChecks({ readOnShow: false });
  const usage = useAgentUsage(checks.harnesses, false);
  const profiles = useTrackedCodexAccounts([]);
  const agent = accountId
    ? namedAccountAgent(accountId, profiles)
    : checks.harnesses.find(({ id }) => id === harnessId);
  return agent ? (
    <AgentUsageSummary
      agent={agent}
      reading={usage.reading(agent)}
      now={usage.now}
      model={model}
      problemsOnly
    />
  ) : null;
}

export function namedAccountAgent(
  id: string,
  profiles: ReturnType<typeof useTrackedCodexAccounts>,
) {
  const status = profiles.get(id)?.status;
  return status ? { ...status, account_id: id } : undefined;
}

export function CodexAccountUsage({
  agent,
  usage,
  model,
}: {
  agent: HarnessStatus | undefined;
  usage: ReturnType<typeof useAgentUsage>;
  model?: string | null | undefined;
}) {
  if (!agent) return <>Sign-in not checked</>;
  if (agent.status !== "ready") {
    const line = agentLine(agent);
    return <StatusLabel tone={line.tone}>{line.label}</StatusLabel>;
  }
  return (
    <AgentUsageSummary
      agent={agent}
      reading={usage.reading(agent)}
      now={usage.now}
      model={model}
    />
  );
}

export function AgentUsageSummary({
  agent,
  reading,
  now,
  model,
  problemsOnly = false,
}: {
  agent: HarnessStatus;
  reading: UsageReading | undefined;
  now: number;
  model?: string | null | undefined;
  problemsOnly?: boolean;
}) {
  const online = useUsageOnline();
  if (!agent.usable) {
    const line = agentLine(agent);
    return problemsOnly && agent.problem ? (
      <StatusLabel tone={line.tone}>{line.label}</StatusLabel>
    ) : null;
  }
  const windows = visibleUsageWindows(reading, now);
  // A model is affected only by a confirmed account-wide or exact model limit.
  const applicable = windows.filter(
    ({ scope }) =>
      scope === "account" || (scope?.model === model && model != null),
  );
  const unscoped = windows.filter(
    ({ scope }) => !scope || (scope !== "account" && scope.model === null),
  );
  const window = tightestUsage(
    model === undefined && !problemsOnly ? windows : applicable,
  );
  const unknown = tightestUsage(unscoped);
  const signedOut = reading?.answer?.state === "signed_out";
  const failure =
    reading?.phase === "done" &&
    (reading.answer === null ||
      reading.answer.state === "unavailable" ||
      reading.answer.state === "identity_unknown");

  if (signedOut) return <StatusLabel tone="attention">Signed out</StatusLabel>;
  if (problemsOnly && online && !failure && window?.used_percent !== 100)
    return null;
  if (
    !agent.supports_usage ||
    agent.status === "not_subscription" ||
    reading?.answer?.state === "not_reported"
  )
    return problemsOnly ? (
      online ? null : (
        <StatusLabel tone="attention">Offline</StatusLabel>
      )
    ) : (
      <>Not reported</>
    );

  const selected = window ?? unknown;
  const readAt = reading?.observation?.read_at;
  if (!selected || readAt == null)
    return !online ? (
      <StatusLabel tone="attention">Offline</StatusLabel>
    ) : failure ? (
      <>Couldn’t check usage</>
    ) : problemsOnly ? null : (
      <>No current usage reading</>
    );
  const age = ago(new Date(readAt * 1000).toISOString(), now);
  const reset =
    selected.resets_at === null
      ? null
      : formatUsageResetTime(selected.resets_at * 1000, now);
  const percent = new Intl.NumberFormat(undefined, {
    maximumFractionDigits: 2,
  });
  const used = percent.format(selected.used_percent);
  const remaining = percent.format(100 - selected.used_percent);
  const scope = selected.scope;
  const subject =
    scope === "account"
      ? selected.label
      : `${selected.label}${scope ? ` (${scope.model ?? "model limit"})` : " (scope unknown)"}`;
  return (
    <StatusLabel
      tone={selected.used_percent >= 80 ? "attention" : "neutral"}
      size="caption"
      className="min-w-0 items-start whitespace-normal [&>[data-slot=status-dot]]:mt-1"
    >
      <span className="min-w-0 wrap-anywhere">
        {selected.used_percent === 100 && "Reported limit reached · "}
        {subject} · {used}% used · {remaining}% remaining ·{" "}
        {now - readAt * 1000 >= USAGE_FRESH_MS ? "Last read" : "Read"} {age}
        {reset
          ? ` · Resets ${reset.today ? "at " : ""}${reset.localTime}`
          : " · Reset time unavailable"}
        {!online ? " · Offline" : failure && " · Couldn’t refresh usage"}
      </span>
    </StatusLabel>
  );
}
