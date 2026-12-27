import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type Ref,
} from "react";
import {
  Ellipsis,
  LogIn,
  Plus,
  Star,
  Trash2,
  UserRound,
} from "@/features/settings/icons";
import { Input } from "@/components/ui/input";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { FieldError } from "@/components/ui/field";
import { IconButton } from "@/components/ui/icon-button";
import { StatusLabel } from "@/components/ui/status-label";
import { ConfirmPopover } from "@/components/ui/confirm-popover";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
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
import { UsageDialog } from "@/features/sync-status/UsageDialog";
import { CodexAccountUsage } from "@/features/sync-status/AgentUsageSummary";
import {
  tightestUsage,
  useAgentUsage,
  visibleUsageWindows,
} from "@/features/sync-status/agent-usage";
import {
  namedAccountAgent,
  useAgentChecks,
  useTrackedCodexAccounts,
} from "@/features/chats/harness-store";
import { agentLine } from "./agents";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
  SettingsRowTile,
} from "./layout/SettingsList";
import { SettingsSection } from "./layout/SettingsSection";

const namedAccountFeedback = {
  ...feedback,
  verification_failed:
    "Couldn’t verify this Codex account. Use Codex 0.169.0 or newer with a ChatGPT account, or choose System login for a new Chat.",
};

export function CodexSystemLogin({
  agent,
  checkAgain,
  onDefaultChange,
}: {
  agent: HarnessStatus | undefined;
  checkAgain: () => void | Promise<void>;
  onDefaultChange?: (account: CodexAccount | null | undefined) => void;
}) {
  const client = useChatClient();
  const { phase, busy, canCancel, signIn, cancel } = useCodexSignIn(checkAgain);
  const [accounts, setAccounts] = useState<CodexAccount[]>([]);
  const profiles = useTrackedCodexAccounts(accounts.map(({ id }) => id));
  const { checks } = useAgentChecks({ readOnShow: false });
  const usage = useAgentUsage(checks.harnesses, false);
  const [usageView, setUsageView] = useState<string | null>(null);
  const usageId = useId();
  const usageButton = useRef<HTMLButtonElement>(null);
  const [defaultAccount, setDefaultAccount] = useState<string | null>();
  const [savingDefault, setSavingDefault] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [cleanup, setCleanup] = useState<string[]>([]);
  const [finishedAdds, setFinishedAdds] = useState(0);
  const [listFailed, setListFailed] = useState(false);
  const [adding, setAdding] = useState(false);
  const [addedMessage, setAddedMessage] = useState("");
  const [activeChildSignIns, setActiveChildSignIns] = useState<
    ReadonlySet<string>
  >(() => new Set());
  const onChildSignInBusyChange = useCallback(
    (target: string, childBusy: boolean) => {
      setActiveChildSignIns((current) => {
        if (childBusy === current.has(target)) return current;
        const next = new Set(current);
        if (childBusy) next.add(target);
        else next.delete(target);
        return next;
      });
    },
    [],
  );
  const activeSignInTarget = busy
    ? "system"
    : (activeChildSignIns.values().next().value ?? null);
  const anySignInBusy = activeSignInTarget !== null;
  const addButton = useRef<HTMLButtonElement>(null);
  const restoreAddFocusRef = useRef(false);
  const systemActions = useRef<HTMLButtonElement>(null);
  const accountButtons = useRef(new Map<string, HTMLButtonElement>());
  const installed = Boolean(agent);
  const catalogRequest = useRef(0);
  const refreshAccounts = useCallback(
    (signal?: AbortSignal) => {
      const started = ++catalogRequest.current;
      const current = () =>
        started === catalogRequest.current && !signal?.aborted;
      return Promise.resolve()
        .then(() =>
          Promise.all([client.codexAccounts(), client.codexDefaultAccount()]),
        )
        .then(
          ([profiles, defaultId]) => {
            if (!current()) return;
            setAccounts(profiles);
            setDefaultAccount(defaultId);
            setListFailed(false);
          },
          () => {
            if (current()) setListFailed(true);
          },
        );
    },
    [client],
  );
  useEffect(() => {
    if (!adding && !anySignInBusy && restoreAddFocusRef.current) {
      restoreAddFocusRef.current = false;
      addButton.current?.focus();
    }
  }, [adding, anySignInBusy]);
  useEffect(() => {
    if (anySignInBusy || !client.pendingCodexCleanup) return;
    let current = true;
    void client.pendingCodexCleanup().then(
      (ids) => current && setCleanup(ids),
      () =>
        current &&
        setAddedMessage("Couldn’t check for leftover Codex account files."),
    );
    return () => {
      current = false;
    };
  }, [client, anySignInBusy, finishedAdds]);
  useEffect(() => {
    if (!installed) return;
    const controller = new AbortController();
    void refreshAccounts(controller.signal);
    return () => controller.abort();
  }, [refreshAccounts, installed]);

  const defaultProfile =
    accounts.find((account) => account.id === defaultAccount) ?? null;
  useEffect(
    () =>
      onDefaultChange?.(
        defaultAccount === undefined ? undefined : defaultProfile,
      ),
    [defaultAccount, defaultProfile, onDefaultChange],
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
      setAddedMessage(`${account.name} removed.`);
      const next = accounts[index + 1] ?? accounts[index - 1];
      (next ? accountButtons.current.get(next.id) : addButton.current)?.focus();
    } catch (reason) {
      const pending = await client
        .pendingCodexCleanup?.()
        .catch((): string[] => []);
      if (!pending?.includes(account.id)) throw reason;
      setCleanup(pending);
      setAccounts((profiles) =>
        profiles.filter((profile) => profile.id !== account.id),
      );
      setDefaultAccount((id) => (id === account.id ? null : id));
      addButton.current?.focus();
    } finally {
      setRemoving(false);
    }
  }

  async function retryCleanup() {
    setRemoving(true);
    const remaining: string[] = [];
    for (const id of cleanup) {
      try {
        await client.retryCodexCleanup(id);
      } catch {
        remaining.push(id);
      }
    }
    setCleanup(remaining);
    setRemoving(false);
    if (remaining.length === 0) {
      setAddedMessage("Codex account cleanup complete.");
      addButton.current?.focus();
    }
  }

  if (!agent && phase === "idle" && !adding) return null;

  const line = agent ? agentLine(agent) : undefined;
  const ready = agent?.status === "ready";
  const retry = !busy && phase !== "idle" && (phase !== "signed_in" || !ready);
  const message =
    phase === "idle" || (phase === "signed_in" && ready)
      ? ready && agent.supports_usage
        ? null
        : agent?.status === "not_signed_in"
          ? "Continue in your browser to use Codex."
          : "Uses your Codex login on this computer."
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

  const defaultAction = (account: CodexAccount | null) => {
    const id = account?.id ?? null;
    const isDefault = defaultAccount === id;
    return (
      <DropdownMenuItem
        disabled={
          isDefault || savingDefault || removing || defaultAccount === undefined
        }
        reason={isDefault ? "Already the default" : undefined}
        onSelect={() => void chooseDefault(account)}
      >
        <Star aria-hidden />
        Make default
      </DropdownMenuItem>
    );
  };
  // Nearly used up, the default account names the one with the most left.
  function mostLeftLine(isDefault: boolean): string | null {
    if (!isDefault) return null;
    const left = (status: HarnessStatus | undefined) => {
      const window =
        status?.status === "ready"
          ? tightestUsage(visibleUsageWindows(usage.reading(status), usage.now))
          : undefined;
      return window ? 100 - window.used_percent : null;
    };
    const chosen = defaultAccount
      ? namedAccountAgent(defaultAccount, profiles)
      : agent;
    const remaining = left(chosen);
    if (remaining === null || remaining >= 10) return null;
    const best = [
      { name: "System login", left: left(agent) },
      ...accounts.map(({ id, name }) => ({
        name,
        left: left(namedAccountAgent(id, profiles)),
      })),
    ].reduce<{ name: string; left: number } | null>(
      (most, entry) =>
        entry.left !== null && entry.left > (most?.left ?? remaining)
          ? { name: entry.name, left: entry.left }
          : most,
      null,
    );
    return best ? `Nearly used up. “${best.name}” has the most left.` : null;
  }
  const systemMenu = button === "Sign in again";
  const showMeters =
    agent?.supports_usage ||
    accounts.some(({ id }) => profiles.get(id)?.status?.supports_usage);
  function meter(account?: CodexAccount) {
    const status = account ? namedAccountAgent(account.id, profiles) : agent;
    const id = `${usageId}-${account?.id ?? "system"}`;
    if (!status?.supports_usage || status.status !== "ready") return null;
    return (
      <Button
        type="button"
        variant="ghost"
        size="compact-wrap"
        className="max-w-full"
        aria-describedby={id}
        aria-label={`View usage for ${account?.name ?? "System login"}`}
        onClick={(event) => {
          usageButton.current = event.currentTarget;
          setUsageView(account?.id ?? "system");
        }}
      >
        <span id={id} className="contents">
          <CodexAccountUsage agent={status} usage={usage} meter="settings" />
        </span>
      </Button>
    );
  }

  return (
    <SettingsSection
      title="Accounts"
      actions={
        <Button
          ref={addButton}
          type="button"
          variant="outline"
          size="sm"
          disabled={!agent || anySignInBusy}
          aria-disabled={adding || undefined}
          aria-expanded={adding}
          onClick={() => {
            if (adding) return;
            setAddedMessage("");
            setAdding(true);
          }}
        >
          <Plus aria-hidden />
          Add account
        </Button>
      }
    >
      {usageView && (
        <UsageDialog
          system={agent}
          accounts={accounts}
          usage={usage}
          view={usageView}
          onView={setUsageView}
          returnFocus={usageButton}
        />
      )}
      <SettingsList footerTone="recessed" className="codex-accounts">
        {showMeters && (
          <div className="account-columns flex items-center gap-2 bg-muted text-xs text-muted-foreground">
            <span className="mr-auto">Account</span>
            <span>Remaining</span>
            <span className="account-reset">Resets</span>
          </div>
        )}
        <SettingsRow
          className="codex-account-row"
          leading={
            <SettingsRowTile>
              <UserRound size={18} />
            </SettingsRowTile>
          }
          title={
            <AccountTitle
              name="System login"
              isDefault={defaultAccount === null}
            />
          }
          description={
            message ? (
              <span role="status">{message}</span>
            ) : (
              (mostLeftLine(defaultAccount === null) ?? "Signed in")
            )
          }
          detail={
            ready && !message ? (
              meter()
            ) : (
              <StatusLabel
                size="caption"
                tone={busy ? "neutral" : (line?.tone ?? "neutral")}
              >
                {busy
                  ? "Signing in"
                  : ready
                    ? "Signed in"
                    : (line?.label ?? "Sign-in not checked")}
              </StatusLabel>
            )
          }
          trailing={
            <div className="flex items-center gap-2">
              {!systemMenu && (
                <Button
                  type="button"
                  variant={
                    button === "Sign in" && !defaultAccount
                      ? "default"
                      : "outline"
                  }
                  size="sm"
                  disabled={(busy && !canCancel) || (!busy && anySignInBusy)}
                  onClick={(event) => {
                    if (canCancel) void cancel();
                    else if (button === "Check again") void checkAgain();
                    else {
                      const opener = event.currentTarget;
                      void signIn().then((outcome) => {
                        if (
                          outcome === "signed_in" &&
                          document.activeElement === opener
                        )
                          systemActions.current?.focus();
                      });
                    }
                  }}
                >
                  {button}
                </Button>
              )}
              <AccountMenu name="System login" triggerRef={systemActions}>
                {defaultAction(null)}
                {systemMenu && (
                  <DropdownMenuItem
                    disabled={anySignInBusy}
                    onSelect={() => void signIn()}
                  >
                    <LogIn aria-hidden />
                    Sign in again
                  </DropdownMenuItem>
                )}
              </AccountMenu>
            </div>
          }
        />
        {accounts.map((account, index) => (
          <NamedCodexAccount
            key={account.id}
            account={account}
            checkAgain={checkAgain}
            usage={meter(account)}
            signedIn={
              mostLeftLine(defaultAccount === account.id) ?? "Signed in"
            }
            readiness={profiles.get(account.id)?.status ?? undefined}
            isDefault={defaultAccount === account.id}
            defaultAction={defaultAction(account)}
            removalDisabled={
              savingDefault || removing || activeChildSignIns.has(account.id)
            }
            otherSignInBusy={anySignInBusy && activeSignInTarget !== account.id}
            onSignInBusyChange={onChildSignInBusyChange}
            removing={removing}
            onRemove={() => remove(account, index)}
            onButton={(button) => {
              if (button) accountButtons.current.set(account.id, button);
              else accountButtons.current.delete(account.id);
            }}
          />
        ))}
        {adding && (
          <AddCodexAccount
            accounts={accounts}
            refresh={refreshAccounts}
            otherSignInBusy={anySignInBusy && activeSignInTarget !== "add"}
            onSignInBusyChange={onChildSignInBusyChange}
            onSettled={() => setFinishedAdds((count) => count + 1)}
            onClose={(message) => {
              restoreAddFocusRef.current = true;
              setAdding(false);
              setAddedMessage(message);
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
      {addedMessage && (
        <p role="status" className="wrap-anywhere">
          {addedMessage}
        </p>
      )}
      {cleanup.length > 0 && (
        <p role="status">
          Local files remain after a removal or interrupted sign-in. Close any
          related Codex sessions, then retry cleanup.{" "}
          <Button
            type="button"
            variant="ghost"
            size="compact"
            disabled={removing || anySignInBusy}
            onClick={() => void retryCleanup()}
          >
            Retry cleanup
          </Button>
        </p>
      )}
    </SettingsSection>
  );
}

function AccountTitle({
  name,
  isDefault,
}: {
  name: string;
  isDefault: boolean;
}) {
  return (
    <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
      <span className="min-w-0 wrap-anywhere">{name}</span>
      {isDefault && (
        <Badge variant="filled" size="sm">
          Default
        </Badge>
      )}
    </span>
  );
}

function AccountMenu({
  name,
  triggerRef,
  children,
}: {
  name: string;
  triggerRef: Ref<HTMLButtonElement>;
  children: React.ReactNode;
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton
          ref={triggerRef}
          label={`Actions for ${name}`}
          size="icon-row-action"
        >
          <Ellipsis aria-hidden />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">{children}</DropdownMenuContent>
    </DropdownMenu>
  );
}

function NamedCodexAccount({
  account,
  checkAgain,
  defaultAction,
  isDefault,
  removalDisabled,
  otherSignInBusy,
  onSignInBusyChange,
  removing,
  onRemove,
  onButton,
  usage,
  readiness,
  signedIn,
}: {
  signedIn: string;
  account: CodexAccount;
  checkAgain: () => void | Promise<void>;
  usage: React.ReactNode;
  readiness: HarnessStatus | undefined;
  defaultAction: React.ReactNode;
  isDefault: boolean;
  removalDisabled: boolean;
  otherSignInBusy: boolean;
  onSignInBusyChange: (target: string, busy: boolean) => void;
  removing: boolean;
  onRemove: () => Promise<void>;
  onButton: (button: HTMLButtonElement | null) => void;
}) {
  const { phase, busy, canCancel, signIn, cancel } = useCodexSignIn(checkAgain);
  useEffect(() => {
    onSignInBusyChange(account.id, busy);
    return () => onSignInBusyChange(account.id, false);
  }, [account.id, busy, onSignInBusyChange]);
  const actions = useRef<HTMLButtonElement>(null);
  const [confirming, setConfirming] = useState(false);
  const [removeFailure, setRemoveFailure] = useState<FailureDescription>();
  const line = readiness ? agentLine(readiness) : undefined;
  const ready = readiness?.status === "ready";
  const failed = phase !== "idle" && phase !== "signed_in" && !busy;
  const label = busy
    ? "Cancel sign-in"
    : failed
      ? "Retry sign-in"
      : readiness?.status === "not_signed_in"
        ? "Sign in"
        : "Sign in again";
  function signInAccount(opener?: HTMLButtonElement) {
    void signIn(undefined, account.id).then((outcome) => {
      if (
        outcome === "signed_in" &&
        opener &&
        document.activeElement === opener
      )
        actions.current?.focus();
    });
  }
  return (
    <SettingsRow
      className="codex-account-row"
      leading={
        <SettingsRowTile>
          <UserRound size={18} aria-hidden />
        </SettingsRowTile>
      }
      title={<AccountTitle name={account.name} isDefault={isDefault} />}
      description={
        phase !== "idle" && phase !== "signed_in" ? (
          <span role="status">{namedAccountFeedback[phase]}</span>
        ) : ready ? (
          signedIn
        ) : undefined
      }
      detail={
        ready && !busy ? (
          usage
        ) : (
          <StatusLabel
            size="caption"
            tone={busy ? "neutral" : (line?.tone ?? "neutral")}
          >
            {busy
              ? "Signing in"
              : ready
                ? "Signed in"
                : (line?.label ?? "Sign-in not checked")}
          </StatusLabel>
        )
      }
      trailing={
        <div className="flex items-center gap-2">
          {label !== "Sign in again" && (
            <Button
              type="button"
              variant="outline"
              size="sm"
              aria-label={`${label} for ${account.name}`}
              disabled={(busy && !canCancel) || (!busy && otherSignInBusy)}
              onClick={(event) => {
                if (canCancel) void cancel();
                else signInAccount(event.currentTarget);
              }}
            >
              {label}
            </Button>
          )}
          <ConfirmPopover
            open={confirming}
            onOpenChange={(open) => {
              setConfirming(open);
              setRemoveFailure(undefined);
            }}
            title={`Remove ${account.name}?`}
            description={
              isDefault
                ? "Chats using this account keep their history. New Chats will use System login."
                : "Chats using this account keep their history and can’t continue."
            }
            icon={<Trash2 aria-hidden />}
            confirmLabel="Remove account"
            confirmVariant="destructive"
            busy={removing}
            error={removeFailure ?? null}
            returnFocus={actions}
            onConfirm={() => {
              void onRemove().catch((reason) =>
                setRemoveFailure(
                  describeFailure(reason, "remove the Codex account"),
                ),
              );
            }}
            anchor={
              <div>
                <AccountMenu
                  name={account.name}
                  triggerRef={(button) => {
                    actions.current = button;
                    onButton(button);
                  }}
                >
                  {defaultAction}
                  {label === "Sign in again" && (
                    <DropdownMenuItem
                      disabled={busy || otherSignInBusy}
                      onSelect={() => signInAccount()}
                    >
                      <LogIn aria-hidden />
                      Sign in again
                    </DropdownMenuItem>
                  )}
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    disabled={busy || removalDisabled}
                    variant="destructive"
                    onSelect={() => setConfirming(true)}
                  >
                    <Trash2 aria-hidden />
                    Remove account
                  </DropdownMenuItem>
                </AccountMenu>
              </div>
            }
          />
        </div>
      }
    />
  );
}

function AddCodexAccount({
  accounts,
  refresh,
  otherSignInBusy,
  onSignInBusyChange,
  onSettled,
  onClose,
}: {
  accounts: CodexAccount[];
  refresh: () => Promise<void>;
  otherSignInBusy: boolean;
  onSignInBusyChange: (target: string, busy: boolean) => void;
  onSettled: () => void;
  onClose: (message: string) => void;
}) {
  const label = useId();
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    field.current?.focus();
  }, []);
  const [name, setName] = useState("");
  const [rejection, setRejection] = useState<{
    key: string;
    accounts: CodexAccount[];
  }>();
  const normalize = (value: string) =>
    value
      .replace(/\p{Default_Ignorable_Code_Point}/gu, "")
      .replace(/\p{White_Space}+/gu, " ")
      .trim()
      .toLowerCase();
  const labelKey = normalize(name);
  const conflict =
    (rejection?.accounts === accounts && rejection.key === labelKey) ||
    labelKey === "system login" ||
    accounts.some((account) => normalize(account.name) === labelKey);
  const { phase, busy, canCancel, signIn, cancel } = useCodexSignIn(refresh);
  useEffect(() => {
    onSignInBusyChange("add", busy);
    return () => onSignInBusyChange("add", false);
  }, [busy, onSignInBusyChange]);
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (!labelKey || conflict || busy || otherSignInBusy) return;
        field.current?.focus();
        void signIn(name.trim()).then((result) => {
          onSettled();
          if (result === "signed_in") {
            onClose("Codex account added.");
          } else if (result === "name_in_use") {
            setRejection({ key: labelKey, accounts });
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
              readOnly={busy}
              aria-invalid={conflict}
              aria-describedby={conflict ? `${label}-error` : undefined}
              ref={field}
              onChange={(event) => setName(event.currentTarget.value)}
            />
            {conflict && (
              <FieldError id={`${label}-error`}>
                {feedback.name_in_use}
              </FieldError>
            )}
            {phase !== "idle" &&
              phase !== "signed_in" &&
              phase !== "name_in_use" && (
                <span role="status">{namedAccountFeedback[phase]}</span>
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
            <Button
              type="submit"
              size="sm"
              disabled={busy || otherSignInBusy || !labelKey || conflict}
            >
              Sign in
            </Button>
          </div>
        }
      />
    </form>
  );
}
