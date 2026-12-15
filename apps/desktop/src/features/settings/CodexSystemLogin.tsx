import { useEffect, useId, useRef, useState } from "react";
import { Plus, Trash2, UserRound } from "lucide-react";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { StatusLabel } from "@/components/ui/status-label";
import { ConfirmPopover } from "@/components/ui/confirm-popover";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  useChatClient,
  type CodexAccount,
  type HarnessStatus,
} from "@/features/chats/client";
import {
  codexSignInFeedback as feedback,
  useCodexSignIn,
} from "@/features/chats/use-codex-sign-in";
import {
  CodexAccountUsage,
  namedAccountAgent,
} from "@/features/sync-status/AgentUsageSummary";
import { useAgentUsage } from "@/features/sync-status/agent-usage";
import { useAgentChecks, useTrackedCodexAccounts } from "./agent-checks";
import { agentLine } from "./agents";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
  SettingsRowTile,
} from "./layout/SettingsList";
import { SettingsSection } from "./layout/SettingsSection";

export function CodexSystemLogin({
  agent,
  checkAgain,
  onDefaultChange,
  usage,
}: {
  agent: HarnessStatus | undefined;
  checkAgain: () => void | Promise<void>;
  onDefaultChange?: (name: string | null) => void;
  usage?: React.ReactNode;
}) {
  const client = useChatClient();
  const { phase, busy, canCancel, signIn, cancel } = useCodexSignIn(checkAgain);
  const [accounts, setAccounts] = useState<CodexAccount[]>([]);
  const profiles = useTrackedCodexAccounts(accounts.map(({ id }) => id));
  const { checks } = useAgentChecks({ readOnShow: false });
  const namedUsage = useAgentUsage(checks.harnesses, false);
  const [defaultAccount, setDefaultAccount] = useState<string | null>();
  const [savingDefault, setSavingDefault] = useState(false);
  const [removal, setRemoval] = useState<string>();
  const [removing, setRemoving] = useState(false);
  const [removeFailure, setRemoveFailure] = useState<FailureDescription>();
  const [listFailed, setListFailed] = useState(false);
  const [adding, setAdding] = useState(false);
  const [addedMessage, setAddedMessage] = useState("");
  const addButton = useRef<HTMLButtonElement>(null);
  const accountButtons = useRef(new Map<string, HTMLButtonElement>());
  const installed = Boolean(agent);
  async function refreshAccounts() {
    try {
      const [profiles, defaultId] = await Promise.all([
        client.codexAccounts(),
        client.codexDefaultAccount(),
      ]);
      setAccounts(profiles);
      setDefaultAccount(defaultId);
      setListFailed(false);
    } catch {
      setListFailed(true);
    }
  }
  useEffect(() => {
    if (!installed) return;
    let current = true;
    void Promise.all([
      client.codexAccounts(),
      client.codexDefaultAccount(),
    ]).then(
      ([profiles, defaultId]) => {
        if (current) {
          setAccounts(profiles);
          setDefaultAccount(defaultId);
        }
      },
      () => {
        if (current) setListFailed(true);
      },
    );
    return () => {
      current = false;
    };
  }, [client, installed]);

  const defaultName =
    accounts.find((account) => account.id === defaultAccount)?.name ?? null;
  useEffect(
    () => onDefaultChange?.(defaultName),
    [defaultName, onDefaultChange],
  );

  async function chooseDefault(account: CodexAccount | null) {
    setSavingDefault(true);
    try {
      const id = account?.id ?? null;
      await client.setCodexDefaultAccount(id);
      setDefaultAccount(id);
      setAddedMessage(
        `${account?.name ?? "System login"} is the default for new Chats.`,
      );
    } catch {
      setAddedMessage("Couldn’t change the default account. Try again.");
    } finally {
      setSavingDefault(false);
    }
  }

  async function remove(account: CodexAccount, index: number) {
    setRemoving(true);
    try {
      await client.removeCodexAccount(account.id);
      setAccounts((profiles) =>
        profiles.filter((profile) => profile.id !== account.id),
      );
      setDefaultAccount((id) => (id === account.id ? null : id));
      setRemoval(undefined);
      setAddedMessage(`${account.name} removed.`);
      const next = accounts[index + 1] ?? accounts[index - 1];
      (next ? accountButtons.current.get(next.id) : addButton.current)?.focus();
    } catch (reason) {
      setRemoveFailure(describeFailure(reason, "remove the Codex account"));
    } finally {
      setRemoving(false);
    }
  }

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

  const defaultControl = (account: CodexAccount | null) => {
    const id = account?.id ?? null;
    return defaultAccount === id ? (
      <StatusLabel tone="neutral">Default</StatusLabel>
    ) : (
      <Button
        type="button"
        variant="ghost"
        size="sm"
        aria-label={`Make ${account?.name ?? "System login"} the default`}
        disabled={savingDefault || removing || defaultAccount === undefined}
        onClick={() => void chooseDefault(account)}
      >
        Make default
      </Button>
    );
  };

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
            <div className="flex items-center gap-2">
              {defaultControl(null)}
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
            </div>
          }
        />
        {accounts.map((account, index) => (
          <NamedCodexAccount
            key={account.id}
            account={account}
            usage={
              <CodexAccountUsage
                agent={namedAccountAgent(account.id, profiles)}
                usage={namedUsage}
              />
            }
            readiness={profiles.get(account.id)?.status?.status}
            onButton={(button) => {
              if (button) accountButtons.current.set(account.id, button);
              else accountButtons.current.delete(account.id);
            }}
            actions={
              <>
                {defaultControl(account)}
                <ConfirmPopover
                  open={removal === account.id}
                  onOpenChange={(open) => {
                    setRemoval(open ? account.id : undefined);
                    setRemoveFailure(undefined);
                  }}
                  title={`Remove ${account.name}?`}
                  description={
                    defaultAccount === account.id
                      ? "Chats using this account keep their history. New Chats will use System login."
                      : "Chats using this account keep their history and can’t continue."
                  }
                  icon={<Trash2 aria-hidden />}
                  confirmLabel="Remove account"
                  confirmVariant="destructive"
                  busy={removing}
                  error={removeFailure ?? null}
                  onConfirm={() => void remove(account, index)}
                  trigger={
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      aria-label={`Remove ${account.name}`}
                      disabled={busy || savingDefault || removing}
                    >
                      Remove
                    </Button>
                  }
                />
              </>
            }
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
        <SettingsListFooter>
          The default applies to new Chats. Scheduled Automations use System
          login.
        </SettingsListFooter>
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

function NamedCodexAccount({
  account,
  actions,
  onButton,
  usage,
  readiness,
}: {
  account: CodexAccount;
  usage: React.ReactNode;
  readiness: HarnessStatus["status"] | undefined;
  actions: React.ReactNode;
  onButton: (button: HTMLButtonElement | null) => void;
}) {
  const { phase, busy, canCancel, signIn, cancel } = useCodexSignIn(() => {});
  const label = busy
    ? "Cancel sign-in"
    : phase === "idle" || phase === "signed_in"
      ? readiness === "not_signed_in"
        ? "Sign in"
        : "Sign in again"
      : "Retry sign-in";
  return (
    <SettingsRow
      leading={
        <SettingsRowTile>
          <UserRound aria-hidden />
        </SettingsRowTile>
      }
      title={account.name}
      description={
        busy || (phase !== "idle" && phase !== "signed_in") ? (
          <span role="status">{feedback[phase]}</span>
        ) : (
          usage
        )
      }
      detail={
        readiness === "ready" && !busy ? (
          <StatusLabel tone="neutral">Signed in</StatusLabel>
        ) : undefined
      }
      trailing={
        <div className="flex items-center gap-2">
          <Button
            ref={onButton}
            type="button"
            variant="outline"
            size="sm"
            aria-label={`${label} for ${account.name}`}
            disabled={busy && !canCancel}
            onClick={() => {
              if (canCancel) void cancel();
              else void signIn(undefined, account.id);
            }}
          >
            {label}
          </Button>
          {actions}
        </div>
      }
    />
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
