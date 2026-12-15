import { useEffect, useId, useRef, useState } from "react";
import { Plus, UserRound } from "lucide-react";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { StatusLabel } from "@/components/ui/status-label";
import {
  useChatClient,
  type CodexAccount,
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

function useCodexSignIn(checkAgain: () => void | Promise<void>) {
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

  async function signIn(name?: string) {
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
      );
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
  const { phase, busy, canCancel, signIn, cancel } = useCodexSignIn(checkAgain);
  const [accounts, setAccounts] = useState<CodexAccount[]>([]);
  const [listFailed, setListFailed] = useState(false);
  const [adding, setAdding] = useState(false);
  const [addedMessage, setAddedMessage] = useState("");
  const addButton = useRef<HTMLButtonElement>(null);
  const installed = Boolean(agent);
  async function refreshAccounts() {
    try {
      setAccounts(await client.codexAccounts());
      setListFailed(false);
    } catch {
      setListFailed(true);
    }
  }
  useEffect(() => {
    if (!installed) return;
    let current = true;
    void client.codexAccounts().then(
      (profiles) => {
        if (current) setAccounts(profiles);
      },
      () => {
        if (current) setListFailed(true);
      },
    );
    return () => {
      current = false;
    };
  }, [client, installed]);

  if (!agent && phase === "idle") return null;

  const line = agent ? agentLine(agent) : undefined;
  const ready = agent?.status === "ready";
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
    <SettingsSection
      title="Accounts"
      actions={
        <Button
          ref={addButton}
          type="button"
          variant="outline"
          size="sm"
          disabled={!agent || busy}
          aria-expanded={adding}
          onClick={() => {
            setAddedMessage("");
            setAdding(true);
          }}
        >
          <Plus aria-hidden />
          Add account
        </Button>
      }
    >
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
        {accounts.map((account) => (
          <SettingsRow
            key={account.id}
            leading={
              <SettingsRowTile>
                <UserRound aria-hidden />
              </SettingsRowTile>
            }
            title={account.name}
          />
        ))}
        {adding && (
          <AddCodexAccount
            refresh={refreshAccounts}
            onClose={(message) => {
              setAdding(false);
              setAddedMessage(message);
              addButton.current?.focus();
            }}
          />
        )}
      </SettingsList>
      {listFailed && (
        <p role="status">
          Couldn’t list Codex accounts.{" "}
          <Button
            type="button"
            variant="ghost"
            size="compact"
            onClick={() => void refreshAccounts()}
          >
            Retry
          </Button>
        </p>
      )}
      {addedMessage && <p role="status">{addedMessage}</p>}
    </SettingsSection>
  );
}

function AddCodexAccount({
  refresh,
  onClose,
}: {
  refresh: () => Promise<void>;
  onClose: (message: string) => void;
}) {
  const label = useId();
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    field.current?.focus();
  }, []);
  const [name, setName] = useState("");
  const { phase, busy, canCancel, signIn, cancel } = useCodexSignIn(
    async () => {},
  );
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (!name.trim() || busy) return;
        void signIn(name.trim()).then(async (result) => {
          if (result === "signed_in") {
            await refresh();
            onClose("Codex account added.");
          } else if (result === "canceled") {
            onClose("Sign-in canceled.");
          }
        });
      }}
    >
      <SettingsRow
        title={<label htmlFor={label}>Account name</label>}
        description={
          <>
            <Input
              id={label}
              value={name}
              maxLength={80}
              disabled={busy}
              ref={field}
              onChange={(event) => setName(event.currentTarget.value)}
            />
            {phase !== "idle" && phase !== "signed_in" && (
              <span role="status">
                {phase === "verification_failed"
                  ? "Couldn’t verify this Codex account."
                  : feedback[phase]}
              </span>
            )}
          </>
        }
        trailing={
          <div className="flex items-center gap-2">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={busy && !canCancel}
              onClick={() => {
                if (canCancel) void cancel();
                else onClose("");
              }}
            >
              Cancel
            </Button>
            <Button type="submit" size="sm" disabled={busy || !name.trim()}>
              Sign in
            </Button>
          </div>
        }
      />
    </form>
  );
}
