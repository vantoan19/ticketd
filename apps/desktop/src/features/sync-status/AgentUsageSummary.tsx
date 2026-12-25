import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { StatusLabel } from "@/components/ui/status-label";
import { WaitingCard } from "@/features/chats/WaitingCard";
import type { HarnessStatus } from "@/features/chats/client";
import {
  namedAccountAgent,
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
    <UsageProblemCard
      agent={agent}
      reading={usage.reading(agent)}
      now={usage.now}
      model={model}
    />
  ) : null;
}

/** Unified waiting card wrapper for Chat usage problems above the composer. */
export function UsageProblemCard({
  agent,
  reading,
  now,
  model,
}: {
  agent: HarnessStatus;
  reading: UsageReading | undefined;
  now: number;
  model: string | null;
}) {
  const online = useUsageOnline();
  const problem = describeUsageProblem({ agent, reading, now, model, online });
  if (!problem) return null;
  return (
    <WaitingCard
      kind="usage"
      role="status"
      title={problem.title}
      time={problem.time}
    >
      {problem.body}
    </WaitingCard>
  );
}

function describeUsageProblem({
  agent,
  reading,
  now,
  model,
  online,
}: {
  agent: HarnessStatus;
  reading: UsageReading | undefined;
  now: number;
  model: string | null;
  online: boolean;
}): {
  title: string;
  time?: string | undefined;
  body?: string | undefined;
} | null {
  if (!agent.usable) {
    return agent.problem ? { title: agentLine(agent).label } : null;
  }
  const windows = visibleUsageWindows(reading, now);
  const applicable = windows.filter(
    ({ scope }) =>
      scope === "account" || (scope?.model === model && model != null),
  );
  const selected = tightestUsage(applicable);
  const signedOut = reading?.answer?.state === "signed_out";
  const failure =
    reading?.phase === "done" &&
    (reading.answer === null ||
      reading.answer.state === "unavailable" ||
      reading.answer.state === "identity_unknown");
  if (signedOut) return { title: "Signed out" };
  if (online && !failure && selected?.used_percent !== 100) return null;
  if (
    !agent.supports_usage ||
    agent.status === "not_subscription" ||
    reading?.answer?.state === "not_reported"
  )
    return online ? null : { title: "Offline" };
  const readAt = reading?.observation?.read_at;
  if (!selected || readAt == null)
    return !online
      ? { title: "Offline" }
      : failure
        ? { title: "Couldn’t check usage" }
        : null;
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
  const stale = now - readAt * 1000 >= USAGE_FRESH_MS;
  const resetText = reset
    ? `Resets ${reset.today ? "at " : ""}${reset.localTime}`
    : "Reset time unavailable";
  const issue = !online ? " · Offline" : failure && " · Couldn’t refresh usage";
  return {
    title: `${selected.used_percent === 100 ? "Reported limit reached · " : ""}${subject} · ${used}% used · ${remaining}% remaining`,
    time: reset ? resetText : `${stale ? "Last read" : "Read"} ${age}`,
    body: reset
      ? `${stale ? "Last read" : "Read"} ${age}${issue || ""}`
      : `${resetText}${issue || ""}`,
  };
}

type Meter =
  | "picker"
  | "settings"
  | "inline"
  | "trigger"
  | "comparison"
  | "detail"
  | "announcement";

export function CodexAccountUsage({
  agent,
  usage,
  model,
  meter,
}: {
  agent: HarnessStatus | undefined;
  usage: ReturnType<typeof useAgentUsage>;
  model?: string | null | undefined;
  meter?: Meter | undefined;
}) {
  if (!agent) return <>Sign-in not checked</>;
  if (agent.status !== "ready") {
    const line = agentLine(agent);
    return (
      <StatusLabel tone={line.tone} size="caption">
        {line.label}
      </StatusLabel>
    );
  }
  return (
    <AgentUsageSummary
      agent={agent}
      reading={usage.reading(agent)}
      now={usage.now}
      model={model}
      meter={meter}
    />
  );
}

export function AgentUsageSummary({
  agent,
  reading,
  now,
  model,
  problemsOnly = false,
  onDetails,
  meter,
}: (
  | {
      agent: HarnessStatus;
      meter?: Meter | undefined;
    }
  | {
      agent?: undefined;
      meter: "announcement";
    }
) & {
  reading: UsageReading | undefined;
  now: number;
  model?: string | null | undefined;
  problemsOnly?: boolean;
  onDetails?: (button: HTMLButtonElement) => void;
}) {
  const online = useUsageOnline();
  if (agent && !agent.usable) {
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

  if (onDetails && (signedOut || !window || !reading?.observation)) return null;
  if (signedOut) return <StatusLabel tone="attention">Signed out</StatusLabel>;
  if (meter === "announcement" && failure) return <>Couldn’t refresh usage</>;
  if (problemsOnly && online && !failure && window?.used_percent !== 100)
    return null;
  if (
    (agent && !agent.supports_usage) ||
    agent?.status === "not_subscription" ||
    reading?.answer?.state === "not_reported"
  )
    return problemsOnly ? (
      online ? null : (
        <StatusLabel tone="attention">Offline</StatusLabel>
      )
    ) : (
      <>Not reported</>
    );

  const selected = window ?? (problemsOnly ? undefined : unknown);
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
  const stale = now - readAt * 1000 >= USAGE_FRESH_MS;
  const resetText = reset
    ? `Resets ${reset.today && meter !== "picker" ? "at " : ""}${reset.localTime}`
    : "Reset time unavailable";
  const issue = !online ? " · Offline" : failure && " · Couldn’t refresh usage";
  const knownScope = scope === "account" || Boolean(scope?.model);
  const reached = knownScope && selected.used_percent === 100;
  const low = knownScope && selected.used_percent >= 80;
  if (onDetails) {
    if (!reached && !stale && scope === "account" && !issue) return null;
    return (
      <div className="chat-fine flex min-w-0 flex-wrap items-center gap-2">
        <span className="wrap-anywhere">
          {subject} · {stale ? `Last read ${age}` : resetText}
          {stale && reached && reset && ` · ${resetText}`}
        </span>
        <Button
          type="button"
          variant="ghost"
          size="compact"
          onClick={(event) => onDetails(event.currentTarget)}
        >
          Details
        </Button>
      </div>
    );
  }
  if (meter === "announcement")
    return (
      <>
        {remaining}% left{issue}
      </>
    );
  if (meter === "comparison") {
    return (
      <span className="flex min-w-0 flex-col items-end text-right text-xs font-normal text-muted-foreground tabular-nums">
        {low ? (
          <StatusLabel tone="attention" size="caption">
            {reached && !stale ? "Limit reached" : `${remaining}% left`}
          </StatusLabel>
        ) : (
          <span>{remaining}% left</span>
        )}
        <span className="wrap-anywhere">
          {subject} · {stale && "Last read "}
          {age} · {resetText}
          {issue}
        </span>
      </span>
    );
  }
  if (meter === "detail") {
    return (
      <div className="usage-detail flex flex-col gap-3 tabular-nums">
        <div className="flex items-baseline justify-between gap-2">
          <strong className="text-2xl">{remaining}% left</strong>
          <span className="text-muted-foreground">{used}% used</span>
        </div>
        <Progress
          variant="rounded"
          size="full"
          tone={low ? "attention" : "default"}
          value={100 - selected.used_percent}
          aria-label="Remaining"
        />
        <dl className="grid grid-cols-2 gap-2 text-muted-foreground [&>dd]:text-right [&>dd]:text-foreground">
          <dt>Window</dt>
          <dd className="wrap-anywhere">{selected.label}</dd>
          <dt>Applies to</dt>
          <dd className="wrap-anywhere">
            {scope === "account"
              ? "Entire account"
              : (scope?.model ?? (scope ? "Model limit" : "Unknown scope"))}
          </dd>
          <dt>Resets</dt>
          <dd>{reset?.localTime ?? "Unavailable"}</dd>
          <dt>Last read</dt>
          <dd>{age}</dd>
        </dl>
        {(stale || issue) && (
          <span>
            {stale ? "Stale reading" : "Last known reading"}
            {issue}
          </span>
        )}
        {low && (
          <StatusLabel tone="attention">
            {reached && !stale
              ? "Reported limit reached"
              : "Usage is at or above 80%"}
          </StatusLabel>
        )}
      </div>
    );
  }
  if (meter) {
    const compact = meter === "trigger" || meter === "inline";
    const overview = meter === "settings" || meter === "inline";
    const exception = [
      stale && "Stale",
      !online ? "Offline" : failure && "Refresh failed",
    ]
      .filter(Boolean)
      .join(" · ");
    const scopeLabel =
      scope === "account" ? "" : knownScope ? " · Model" : " · Scope unknown";
    const label =
      (reached && !stale
        ? "Limit reached"
        : `${remaining}%${compact || scopeLabel || exception ? " left" : ""}`) +
      scopeLabel;
    return (
      <span className="ml-auto inline-flex min-w-0 flex-wrap items-center justify-end gap-x-2 gap-y-1 text-xs font-normal text-muted-foreground tabular-nums">
        {!reached && !exception && scope === "account" && (
          <Progress
            aria-label="Remaining"
            variant="rounded"
            // A limit ends by itself, so Settings asks for nothing.
            tone={low && !overview ? "attention" : "default"}
            value={100 - selected.used_percent}
          />
        )}
        {low && !overview && (reached || scope !== "account" || exception) ? (
          <StatusLabel size="caption" tone="attention">
            {label}
          </StatusLabel>
        ) : (
          <span className="min-w-9 text-right text-foreground">{label}</span>
        )}
        {exception && <span>{exception}</span>}
        {reached && reset && meter !== "trigger" && (
          <span
            className={meter === "settings" ? "account-limit-reset" : undefined}
          >
            {resetText}
          </span>
        )}
        {meter === "settings" && (
          <span className="account-reset">{reset?.localTime ?? "—"}</span>
        )}
        <span className="sr-only">
          {remaining}% left {subject} · {used}% used · {stale && "Last read "}
          {age} · {resetText}
        </span>
      </span>
    );
  }
  const capacity = (
    <span className="min-w-0 wrap-anywhere">
      {selected.used_percent === 100 && "Reported limit reached · "}
      {subject} · {used}% used · {remaining}% remaining
    </span>
  );
  return (
    <span className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-0.5 text-xs leading-4 text-muted-foreground">
      {selected.used_percent >= 80 ? (
        <StatusLabel
          tone="attention"
          size="caption"
          className="min-w-0 items-start whitespace-normal [&>[data-slot=status-dot]]:mt-1"
        >
          {capacity}
        </StatusLabel>
      ) : (
        capacity
      )}{" "}
      <span className="min-w-0 wrap-anywhere">
        {stale ? "Last read" : "Read"} {age} · {resetText}
        {issue}
      </span>
    </span>
  );
}
