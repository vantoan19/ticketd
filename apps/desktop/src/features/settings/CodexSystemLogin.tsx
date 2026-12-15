import { useEffect, useRef, useState } from "react";
import { UserRound } from "lucide-react";
import { Button } from "@/components/ui/button";
import { StatusLabel } from "@/components/ui/status-label";
import {
  useChatClient,
  type CodexSignInOutcome,
  type HarnessStatus,
} from "@/features/chats/client";
import { agentLine } from "./agents";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "./layout/SettingsList";
import { SettingsSection } from "./layout/SettingsSection";

type Phase =
  | "idle"
  | "launching"
  | "opening"
  | "waiting"
  | "canceling"
  | "checking"
  | CodexSignInOutcome;

const feedback: Record<Exclude<Phase, "idle">, string> = {
  launching: "Starting Codex sign-in…",
  opening: "Opening the Codex sign-in page…",
  waiting: "Finish signing in in your browser.",
  canceling: "Canceling sign-in…",
  checking: "Checking Codex sign-in…",
  signed_in: "Couldn’t verify the System login.",
  canceled: "Sign-in canceled.",
  failed: "Codex couldn’t finish signing in.",
  browser_failed: "Couldn’t open the Codex sign-in page.",
  verification_failed: "Couldn’t verify the System login.",
  timed_out: "The sign-in attempt expired.",
  unavailable: "Codex isn’t available. Check the installation below.",
};

export function CodexSystemLogin({
  agent,
  checkAgain,
  usage,
}: {
  agent: HarnessStatus | undefined;
  checkAgain: () => void | Promise<void>;
  usage?: React.ReactNode;
}) {
  const client = useChatClient();
  const [phase, setPhase] = useState<Phase>("idle");
  const current = useRef<string | null>(null);
  useEffect(() => {
    return () => {
      const attempt = current.current;
      current.current = null;
      if (attempt) void client.cancelCodexSignIn(attempt).catch(() => {});
    };
  }, [client]);

  async function signIn() {
    if (current.current) return;
    const attempt = crypto.randomUUID();
    current.current = attempt;
    setPhase("launching");
    let outcome: CodexSignInOutcome = "failed";
    try {
      outcome = await client.signInToCodex(attempt, (progress) => {
        if (attempt !== current.current) {
          void client.cancelCodexSignIn(attempt).catch(() => {});
          return;
        }
        setPhase((previous) =>
          previous === "canceling"
            ? previous
            : progress === "started"
              ? "opening"
              : "waiting",
        );
      });
      if (attempt !== current.current) return;
      if (outcome === "signed_in") setPhase("checking");
      await checkAgain();
    } catch {
      if (outcome === "signed_in") outcome = "verification_failed";
    } finally {
      if (attempt === current.current) {
        current.current = null;
        setPhase(outcome);
      }
    }
  }

  async function cancel() {
    const attempt = current.current;
    if (!attempt) return;
    setPhase("canceling");
    try {
      await client.cancelCodexSignIn(attempt);
    } catch {
      if (attempt === current.current) setPhase("waiting");
    }
  }

  if (!agent && phase === "idle") return null;

  const line = agent ? agentLine(agent) : undefined;
  const ready = agent?.status === "ready";
  const busy =
    phase === "launching" ||
    phase === "opening" ||
    phase === "waiting" ||
    phase === "canceling" ||
    phase === "checking";
  const canCancel = phase === "opening" || phase === "waiting";
  const retry = !busy && phase !== "idle" && (phase !== "signed_in" || !ready);
  const message =
    phase === "idle" || (phase === "signed_in" && ready)
      ? "Uses your Codex login on this computer."
      : feedback[phase];
  const button = busy
    ? phase === "checking"
      ? "Checking…"
      : "Cancel"
    : retry
      ? "Retry"
      : ready
        ? "Sign in again"
        : agent?.status === "not_signed_in"
          ? "Sign in"
          : "Check again";

  return (
    <SettingsSection title="Accounts">
      <SettingsList>
        <SettingsRow
          leading={
            <SettingsRowTile>
              <UserRound />
            </SettingsRowTile>
          }
          title="System login"
          description={
            <>
              <span role="status">{message}</span>
              {ready && usage && (
                <>
                  <br />
                  {usage}
                </>
              )}
            </>
          }
          detail={
            <StatusLabel tone={busy ? "neutral" : (line?.tone ?? "neutral")}>
              {busy
                ? "Signing in"
                : ready
                  ? "Signed in"
                  : (line?.label ?? "Sign-in not checked")}
            </StatusLabel>
          }
          trailing={
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={busy && !canCancel}
              onClick={() => {
                if (canCancel) void cancel();
                else if (button === "Check again") void checkAgain();
                else void signIn();
              }}
            >
              {button}
            </Button>
          }
        />
      </SettingsList>
    </SettingsSection>
  );
}
