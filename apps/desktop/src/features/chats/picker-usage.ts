import {
  USAGE_FRESH_MS,
  formatUsageResetTime,
  tightestUsage,
  visibleUsageWindows,
  type UsageReading,
} from "@/features/sync-status/agent-usage";

export type PickerUsageSummary = {
  tone: "healthy" | "warning" | "limit";
  stripText: string;
  triggerBadge?: string;
  srText: string;
};

const percentFormat = new Intl.NumberFormat(undefined, {
  maximumFractionDigits: 2,
});

function formatRemaining(usedPercent: number): string {
  const remaining = Math.max(0, Math.min(100, 100 - usedPercent));
  return percentFormat.format(remaining);
}

/**
 * Projects a target's usage reading into the compact Variant D footer strip
 * and optional trigger badge (`>= 80%` used warning, `100%` limit reached).
 */
export function pickerUsageSummary({
  reading,
  now,
  online,
  model,
  supportsUsage,
}: {
  reading: UsageReading | undefined;
  now: number;
  online: boolean;
  model?: string | null | undefined;
  supportsUsage?: boolean | undefined;
}): PickerUsageSummary | null {
  if (reading?.answer?.state === "signed_out") {
    return {
      tone: "warning",
      stripText: "Signed out",
      srText: "Signed out",
    };
  }
  if (supportsUsage === false || reading?.answer?.state === "not_reported") {
    return null;
  }

  const windows = visibleUsageWindows(reading, now);
  const applicable = windows.filter(
    ({ scope }) =>
      scope === "account" || (scope?.model === model && model != null),
  );
  const unscoped = windows.filter(
    ({ scope }) => !scope || (scope !== "account" && scope.model === null),
  );
  const poolWindows =
    model === undefined
      ? windows
      : applicable.length > 0
        ? applicable
        : unscoped;
  const selected = tightestUsage(poolWindows);
  const readAt = reading?.observation?.read_at;

  if (!selected || readAt == null) {
    if (!online) {
      return {
        tone: "warning",
        stripText: "Offline",
        srText: "Offline",
      };
    }
    return null;
  }

  const remainingStr = formatRemaining(selected.used_percent);
  const stale = now - readAt * 1000 >= USAGE_FRESH_MS;
  const reset =
    selected.resets_at === null
      ? null
      : formatUsageResetTime(selected.resets_at * 1000, now);
  const resetText = reset
    ? `Resets ${reset.today ? "at " : ""}${reset.localTime}`
    : null;
  const knownScope =
    selected.scope === "account" || Boolean(selected.scope?.model);
  const statusFlags = [stale ? "Stale" : null, !online ? "Offline" : null];

  if (knownScope && selected.used_percent >= 100 && !stale) {
    const stripText = ["Limit reached", resetText, !online ? "Offline" : null]
      .filter(Boolean)
      .join(" · ");
    return {
      tone: "limit",
      stripText,
      triggerBadge: "Limit",
      srText: [
        `Limit reached on ${selected.label}`,
        resetText,
        !online ? "Offline" : null,
      ]
        .filter(Boolean)
        .join(" · "),
    };
  }

  if (knownScope && selected.used_percent >= 80) {
    const stripText = [`${remainingStr}% left`, resetText, ...statusFlags]
      .filter(Boolean)
      .join(" · ");
    return {
      tone: "warning",
      stripText,
      triggerBadge: `${remainingStr}%`,
      srText: [
        `${remainingStr}% left on ${selected.label}`,
        resetText,
        ...statusFlags,
      ]
        .filter(Boolean)
        .join(" · "),
    };
  }

  const distinctPools: typeof windows = [];
  const seenLabels = new Set<string>();
  for (const window of poolWindows) {
    if (seenLabels.has(window.label)) continue;
    seenLabels.add(window.label);
    distinctPools.push(window);
    if (distinctPools.length === 2) break;
  }

  if (distinctPools.length === 2) {
    const poolText = distinctPools
      .map(
        (pool) => `${pool.label} · ${formatRemaining(pool.used_percent)}% left`,
      )
      .join(" · ");
    const stripText = [poolText, ...statusFlags].filter(Boolean).join(" · ");
    return {
      tone: "healthy",
      stripText,
      srText: stripText,
    };
  }

  const stripText = [
    `${remainingStr}% left`,
    selected.label,
    resetText,
    ...statusFlags,
  ]
    .filter(Boolean)
    .join(" · ");
  return {
    tone: "healthy",
    stripText,
    srText: stripText,
  };
}
