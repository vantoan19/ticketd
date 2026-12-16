import type { HarnessStatus } from "@/features/chats/client";
import { useAgentChecks } from "@/features/settings/agent-checks";

type Status = HarnessStatus["status"];

export function useHarnessStatus(): ((id: string) => Status | undefined) & {
  reason: (id: string) => string | undefined;
} {
  const { checks } = useAgentChecks();
  const find = (id: string) => checks.harnesses.find((item) => item.id === id);
  const missing = checks.complete ? "not_installed" : "unknown";
  const statusOf = (id: string) =>
    checks.phase === "failed"
      ? "unknown"
      : (find(id)?.status ?? (checks.phase === "done" ? missing : undefined));
  return Object.assign(statusOf, {
    reason: (id: string) =>
      checks.phase === "failed" ? undefined : (find(id)?.message ?? undefined),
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
