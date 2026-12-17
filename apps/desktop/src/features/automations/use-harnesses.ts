import type { HarnessStatus } from "@/features/chats/client";
import { useAgentChecks } from "@/features/settings/agent-checks";
import type { FailureDescription } from "@/lib/api/describe-failure";

type Status = HarnessStatus["status"];

export function useHarnessStatus(): ((id: string) => Status | undefined) & {
  reason: (id: string) => string | undefined;
  failure: FailureDescription | null;
  kept: boolean;
  retry: () => Promise<void>;
} {
  const { checks, checkAgain } = useAgentChecks();
  const find = (id: string) => checks.harnesses.find((item) => item.id === id);
  const missing = checks.complete ? "not_installed" : "unknown";
  const statusOf = (id: string) =>
    find(id)?.status ??
    (checks.phase === "done"
      ? missing
      : checks.phase === "failed"
        ? "unknown"
        : undefined);
  return Object.assign(statusOf, {
    reason: (id: string) => find(id)?.message ?? undefined,
    failure: checks.phase === "failed" ? checks.failure : null,
    kept: checks.harnesses.length > 0,
    retry: checkAgain,
  });
}

/** What a harness tile says about this computer, and whether it can be chosen. */
export function harnessStanding(status: Status | undefined): {
  label: string;
  tone: "positive" | "attention" | "neutral";
  usable: boolean;
} {
  switch (status) {
    case undefined:
      return { label: "Checking…", tone: "neutral", usable: true };
    case "ready":
      return { label: "Ready", tone: "positive", usable: true };
    case "not_subscription":
      return { label: "Other sign-in", tone: "neutral", usable: true };
    case "sign_in_unknown":
      return { label: "Sign-in not verified", tone: "neutral", usable: true };
    case "not_signed_in":
      return { label: "Not signed in", tone: "attention", usable: true };
    case "unknown":
      return { label: "Could not check", tone: "neutral", usable: true };
    case "not_installed":
      return { label: "Not installed", tone: "neutral", usable: false };
    case "incompatible":
      return { label: "Needs an update", tone: "neutral", usable: false };
    case "unavailable":
      return { label: "Not available", tone: "neutral", usable: false };
  }
}
