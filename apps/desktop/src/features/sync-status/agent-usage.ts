import { useSyncExternalStore } from "react";
import {
  harnessUsageSchema,
  harnessUsageUpdateSchema,
  usageWindowSchema,
  type HarnessStatus,
} from "@/features/chats/client";
import {
  USAGE_EXPIRY_MS,
  USAGE_FRESH_MS,
  completeUsage,
  useHarnessUsage,
  useUsageNow,
  type UsageReading,
} from "@/features/chats/harness-store";
import { z } from "zod";

export {
  USAGE_EXPIRY_MS,
  USAGE_FRESH_MS,
  completeUsage,
  harnessUsageSchema,
  harnessUsageUpdateSchema,
  usageWindowSchema,
  useUsageNow,
  type UsageReading,
};

export type HarnessUsage = z.infer<typeof harnessUsageSchema>;
export type HarnessUsageUpdate = z.infer<typeof harnessUsageUpdateSchema>;
export type UsageWindow = z.infer<typeof usageWindowSchema>;

export function tightestUsage(windows: readonly UsageWindow[]) {
  return windows.reduce<UsageWindow | undefined>(
    (most, window) =>
      !most || window.used_percent > most.used_percent ? window : most,
    undefined,
  );
}

export function visibleUsageWindows(
  reading: UsageReading | undefined,
  now: number,
) {
  const observation = reading?.observation;
  if (
    observation?.read_at == null ||
    now >= observation.read_at * 1000 + USAGE_EXPIRY_MS
  )
    return [];
  const stale = now >= observation.read_at * 1000 + USAGE_FRESH_MS;
  if (stale && !observation.identity) return [];
  return observation.windows.filter(
    (window) => window.resets_at === null || window.resets_at * 1000 > now,
  );
}

function subscribeOnline(listener: () => void) {
  window.addEventListener("online", listener);
  window.addEventListener("offline", listener);
  return () => {
    window.removeEventListener("online", listener);
    window.removeEventListener("offline", listener);
  };
}

export function useUsageOnline() {
  return useSyncExternalStore(subscribeOnline, () => navigator.onLine);
}

export function formatUsageResetTime(reset: number, now: number) {
  const time = new Date(reset);
  const clock = new Intl.DateTimeFormat(undefined, {
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).format(time);
  const today = time.toDateString() === new Date(now).toDateString();
  const localTime = today
    ? clock
    : `${new Intl.DateTimeFormat(undefined, { weekday: "short" }).format(time)} ${clock}`;
  return { localTime, today };
}

export function useAgentUsage(
  agents: readonly HarnessStatus[],
  visible: boolean,
) {
  return useHarnessUsage(agents, visible);
}
