import { useEffect, useRef, useState } from "react";
import { useChatClient, type CodexSignInOutcome } from "./client";

type Phase =
  | "idle"
  | "launching"
  | "opening"
  | "waiting"
  | "canceling"
  | "checking"
  | CodexSignInOutcome;

export const codexSignInFeedback: Record<Exclude<Phase, "idle">, string> = {
  launching: "Starting Codex sign-in…",
  opening: "Opening the Codex sign-in page…",
  waiting: "Finish signing in in your browser.",
  canceling: "Canceling sign-in…",
  checking: "Checking Codex sign-in…",
  signed_in: "Couldn’t verify the Codex sign-in.",
  different_account:
    "That sign-in used a different account. Sign in with the original account.",
  cleanup_failed:
    "Codex may still be signed in to a different account. Sign in with the original account or remove this profile in Settings.",
  name_in_use: "That name is already in use. Choose a different account name.",
  canceled: "Sign-in canceled.",
  failed: "Codex couldn’t finish signing in.",
  browser_failed: "Couldn’t open the Codex sign-in page.",
  verification_failed: "Couldn’t verify the Codex sign-in.",
  timed_out: "The sign-in attempt expired.",
  unavailable:
    "Codex sign-in is unavailable. Check the account and installation in Settings.",
  update_required:
    "Named accounts need Codex 0.169.0 or later. Update Codex and try again.",
};

export function useCodexSignIn(checkAgain: () => void | Promise<void>) {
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

  async function signIn(
    name?: string,
    accountId?: string,
    restoreChatId?: string,
  ) {
    if (current.current) return;
    const attempt = crypto.randomUUID();
    current.current = attempt;
    setPhase("launching");
    let outcome: CodexSignInOutcome = "failed";
    try {
      outcome = await client.signInToCodex(
        attempt,
        (progress) => {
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
        },
        name,
        accountId,
        ...(restoreChatId === undefined ? [] : [restoreChatId]),
      );
      if (attempt !== current.current) return;
      if (outcome === "signed_in") {
        setPhase("checking");
        await checkAgain();
      }
    } catch {
      if (outcome === "signed_in") outcome = "verification_failed";
    } finally {
      if (attempt === current.current) {
        current.current = null;
        setPhase(outcome);
      }
    }
    return outcome;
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

  const busy =
    phase === "launching" ||
    phase === "opening" ||
    phase === "waiting" ||
    phase === "canceling" ||
    phase === "checking";
  const canCancel = phase === "opening" || phase === "waiting";
  return { phase, busy, canCancel, signIn, cancel };
}
