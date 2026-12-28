import { useEffect, useRef, useState } from "react";
import { Cloud } from "@/lib/icons";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ChoiceTile, ChoiceTiles } from "@/components/ui/choice-tiles";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Progress } from "@/components/ui/progress";
import { Skeleton } from "@/components/ui/skeleton";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { StorageMark } from "@/features/settings/pictures";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { attachments } from "@/lib/api/attachments";
import { toFailure } from "@/lib/api/bridge-failure";
import { workspaceClient } from "@/lib/api/workspace";
import {
  syncApi,
  type SyncSetupOptions,
  type SyncProvider,
  type SyncStatus,
} from "@/lib/sync-api";
import { useNow } from "@/lib/use-now";
import { useChatClient } from "@/features/chats/client";
import { drainSubAgentLinkWrites } from "@/features/chats/sub-agent-link-writes";
import { S3Setup } from "./S3Setup";
import { UseAnotherAccountDialog } from "./UseAnotherAccountDialog";
import { SyncFailure as Failure } from "./SyncFailure";
import { storageName } from "./storage-name";
import {
  contents,
  lastSynced,
  placeOf,
  plural,
  replacesHere,
} from "./sync-words";
import { useCommand } from "./use-sync-command";
import "@/features/settings/settings.css";
import "@/features/settings/pages/attachments.css";
import "./sync.css";
import "@/features/sync/review-dialogs.css";

/**
 * What the person said in step 1. It only matters in step 3 when the storage
 * holds no Workspace: Start then goes straight to the first sync. A Workspace
 * in the storage always preselects Join, whatever was said here.
 */
export type SetupIntent = "start" | "join";

const START = "start";
const RECONNECT = "reconnect";

/** Step 1: starting a Workspace or joining the one already synced. */
export function StartOrJoin({
  intent,
  onIntent,
  onContinue,
  onShown,
}: {
  /** Told which choice is on screen, the default included, so the picture above follows it. */
  onShown?: ((intent: SetupIntent) => void) | undefined;
  intent: SetupIntent | null;
  onIntent: (intent: SetupIntent) => void;
  onContinue: () => void;
}) {
  // What this computer holds, read once: it sets the default and what joining replaces.
  const [held, setHeld] = useState<
    { tickets: number; documents: number } | "unknown" | null
  >(null);
  useEffect(() => {
    let current = true;
    workspaceClient
      .info()
      .then((info) => {
        if (!current) return;
        const next = { tickets: info.tickets, documents: info.documents };
        setHeld(next);
        onShown?.(next.tickets + next.documents === 0 ? "join" : "start");
      })
      .catch(() => {
        // Without the counts Start is the default that replaces nothing.
        if (!current) return;
        setHeld("unknown");
        onShown?.("start");
      });
    return () => {
      current = false;
    };
  }, [onShown]);
  const counts = held && held !== "unknown" ? held : null;
  const empty = counts !== null && counts.tickets + counts.documents === 0;
  const chosen: SetupIntent = intent ?? (empty ? "join" : "start");
  const replaces = counts ? replacesHere(counts) : null;
  return (
    <>
      <SettingsSection
        focusTarget
        title="Start or join"
        caption="Two Workspaces can't be merged later, so join the one you already sync."
      >
        {held === null ? (
          <div role="status" aria-label="Reading this computer">
            <Skeleton className="h-16 w-full" />
          </div>
        ) : (
          <ChoiceTiles
            variant="default"
            aria-label="Start or join"
            value={chosen}
            onValueChange={(value) => {
              const next = value as SetupIntent;
              onIntent(next);
              onShown?.(next);
            }}
          >
            <ChoiceTile
              value="start"
              title="Start with this Workspace"
              description="Your other computers join it later."
            />
            <ChoiceTile
              value="join"
              title="Join from another computer"
              description="Bring the Workspace you already sync here."
            >
              {replaces && (
                <span className="attachments-facts">{replaces}</span>
              )}
            </ChoiceTile>
          </ChoiceTiles>
        )}
      </SettingsSection>
      <div className="sync-footer">
        <SettingsList>
          <SettingsListFooter
            actions={
              <Button
                size="sm"
                disabled={held === null}
                onClick={() => {
                  onIntent(chosen);
                  onContinue();
                }}
              >
                Continue
              </Button>
            }
          >
            Nothing leaves this computer until you connect.
          </SettingsListFooter>
        </SettingsList>
      </div>
    </>
  );
}

/** Step 2: Google Drive or S3, and signing in to it. */
export function WhereItSyncs({
  onBack,
  setupProvider,
  onStorage,
  onBusyChange,
}: {
  /** Told which storage is picked, so the picture above follows. */
  onStorage?: ((storage: SyncProvider) => void) | undefined;
  /** Told while Drive or S3 sign-in/connect is in flight, so lifted rail actions stay disabled. */
  onBusyChange?: ((busy: boolean) => void) | undefined;
  onBack: () => void;
  setupProvider: SyncProvider | undefined;
}) {
  const { busy, failure, run } = useCommand();
  const [storage, setStorage] = useState<SyncProvider>(
    setupProvider ?? "google_drive",
  );
  // An S3 connect in flight: its answer would commit S3 under a Drive screen.
  const [s3Busy, setS3Busy] = useState(false);
  const pending = busy || s3Busy;
  useEffect(() => {
    onBusyChange?.(pending);
    return () => onBusyChange?.(false);
  }, [pending, onBusyChange]);
  // Whether this build has a Google Drive app configuration. Unknown until
  // read; only a plain "no" holds back the button.
  const [configured, setConfigured] = useState<boolean | null>(null);
  useEffect(() => {
    let current = true;
    void attachments
      .driveConfiguration()
      .then((config) => {
        if (current) setConfigured(config.configured);
      })
      .catch(() => {
        // Sign-in still reports why it cannot start.
      });
    return () => {
      current = false;
    };
  }, []);
  return (
    <>
      <SettingsSection
        focusTarget
        title="Where it syncs"
        caption="Use the same one on each computer."
      >
        <ChoiceTiles
          variant="default"
          aria-label="Where it syncs"
          value={storage}
          disabled={busy || s3Busy}
          onValueChange={(value) => {
            const next = value as SyncProvider;
            setStorage(next);
            onStorage?.(next);
          }}
        >
          <ChoiceTile
            value="google_drive"
            title={
              <span className="mark-title">
                <StorageMark provider="google_drive" size={16} />
                Google Drive
              </span>
            }
            description="Sign in with your Google account."
          />
          <ChoiceTile
            value="s3"
            title={
              <span className="mark-title">
                <StorageMark provider="s3" size={16} />
                S3
              </span>
            }
            description="Use a profile from your AWS CLI."
          />
        </ChoiceTiles>
      </SettingsSection>
      {storage === "s3" ? (
        <S3Setup onBack={onBack} onBusyChange={setS3Busy} />
      ) : (
        <>
          <div className="sync-footer">
            <SettingsList>
              <SettingsListFooter
                actions={
                  <>
                    <Button
                      variant="ghost"
                      size="sm"
                      busy={busy}
                      onClick={onBack}
                    >
                      Back
                    </Button>
                    <Button
                      size="sm"
                      disabled={configured === false}
                      busy={busy}
                      onClick={() =>
                        void run(syncApi.connect, "connect Google Drive")
                      }
                    >
                      Connect Google Drive
                      <DesktopIcon name="ExternalLink" size="inherit" />
                    </Button>
                  </>
                }
              >
                Files in your Drive are readable, not encrypted.
              </SettingsListFooter>
            </SettingsList>
          </div>
          {busy && (
            <p role="status" className="sync-status-line sync-waiting">
              Waiting for sign-in in your browser…
            </p>
          )}
          {configured === false && (
            <Alert role="status" className="mt-3">
              <AlertTitle>
                Google Drive isn't set up on this computer
              </AlertTitle>
              <AlertDescription>
                This build of ticketd has no Google Drive app configuration, so
                sign-in can't start. Install a build with Google Drive enabled.
                Your local files are unaffected.
              </AlertDescription>
            </Alert>
          )}
          <Failure>{failure}</Failure>
        </>
      )}
    </>
  );
}

/**
 * Step 3: what the storage already holds, read before anything is written.
 * A Workspace there is joined by default, even when this computer holds
 * tickets; starting a separate one is the second option, never preselected.
 */
export function Choose({
  status,
  intent,
  onDownloaded,
  onReplaced,
  switching: switchingAbove,
  onSwitching,
  onShown,
  onBusyChange,
}: {
  /** Told which way the chosen option moves this Workspace; null while unknown or merged. */
  onShown?: ((way: SetupIntent | null) => void) | undefined;
  /** Told while Start/Join/Reconnect/Disconnect/Switch is in flight, so lifted rail actions stay disabled. */
  onBusyChange?: ((busy: boolean) => void) | undefined;
  switching?: boolean | undefined;
  onSwitching?: ((switching: boolean) => void) | undefined;
  status: SyncStatus;
  /** What step 1 said; unknown when the app was reopened here. */
  intent: SetupIntent | null;
  onDownloaded: (safetyBackup: string | null, syncWarning?: string) => void;
  onReplaced: () => Promise<void>;
}) {
  const now = useNow();
  const { busy, failure, run } = useCommand();
  useEffect(() => {
    onBusyChange?.(busy);
    return () => onBusyChange?.(false);
  }, [busy, onBusyChange]);
  const chatClient = useChatClient();
  const [options, setOptions] = useState<SyncSetupOptions | null>(null);
  const [readFailure, setReadFailure] = useState<FailureDescription | null>(
    null,
  );
  const provider = status.provider;
  // Read again when the person asks, once what the failure said is fixed.
  const [attempt, setAttempt] = useState(0);
  const [choice, setChoice] = useState(START);
  const [confirming, setConfirming] = useState(false);
  const [switchingHere, setSwitchingHere] = useState(false);
  const switching = switchingAbove ?? switchingHere;
  const setSwitching = onSwitching ?? setSwitchingHere;
  const wayOf = (
    read: SyncSetupOptions | null,
    selected: string,
  ): SetupIntent | null => {
    if (!read || selected === RECONNECT) return null;
    return read.existing.some((workspace) => workspace.folder_id === selected)
      ? "join"
      : "start";
  };
  useEffect(() => {
    let current = true;
    onShown?.(null);
    syncApi
      .setupOptions()
      .then((read) => {
        if (!current) return;
        setOptions(read);
        // The folder this Workspace synced with is where it goes back to.
        // Failing that, a Workspace in the storage is what the person came
        // for, even with tickets here: starting another would split it.
        const [first] = read.existing;
        const nextChoice = read.reconnect
          ? RECONNECT
          : first
            ? first.folder_id
            : START;
        setChoice(nextChoice);
        onShown?.(nextChoice === RECONNECT ? null : first ? "join" : "start");
      })
      .catch((reason: unknown) => {
        if (current)
          // The bucket check words its refusals for people: say what to fix.
          setReadFailure(
            describeFailure(reason, `read ${placeOf(provider)}`, {
              readable: provider === "s3",
            }),
          );
      });
    return () => {
      current = false;
    };
  }, [provider, attempt, onShown]);
  const download = options?.existing.find(
    (workspace) => workspace.folder_id === choice,
  );
  const account = status.account ?? "this account";
  const s3 = status.provider === "s3";
  const place = placeOf(status.provider);
  const storage = storageName(status.provider);
  const holdsWorkspace =
    !!options && (options.existing.length > 0 || !!options.reconnect);
  const startsAlone = !!options && !holdsWorkspace;
  const startSync = () => run(syncApi.uploadWorkspace, "start sync");
  // Start, with nothing in the storage to join: straight on to the first sync.
  const autoStarted = useRef(false);
  useEffect(() => {
    if (startsAlone && intent === "start" && !autoStarted.current) {
      autoStarted.current = true;
      void startSync();
    }
    // `startSync` only closes over `run`, which keeps no state of its own.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [startsAlone, intent]);
  const replaces = options ? replacesHere(options.local) : null;
  const where = s3 ? "bucket" : "Drive";
  return (
    <>
      {!options && !readFailure && (
        <p role="status" className="settings-hint">
          {s3
            ? "Checking the bucket and looking for Workspaces…"
            : "Looking for Workspaces in your Drive…"}
        </p>
      )}
      {options && holdsWorkspace && (
        <SettingsSection
          focusTarget
          title={
            options.existing.length > 1
              ? `Your ${where} already has Workspaces`
              : `Your ${where} already has a Workspace`
          }
          caption={
            options.existing.length > 1
              ? "Join one so this computer and your others share one Workspace."
              : "Join it so this computer and your others share one Workspace."
          }
        >
          <div className="sync-stack">
            <ChoiceTiles
              variant="default"
              aria-label="This Workspace"
              value={choice}
              disabled={busy}
              onValueChange={(next) => {
                setChoice(next);
                onShown?.(wayOf(options, next));
              }}
            >
              {options.reconnect && (
                <ChoiceTile
                  value={RECONNECT}
                  title={`Reconnect to “${options.reconnect.name}”`}
                  description={`Changes made here and in ${place} are merged, and nothing is replaced`}
                />
              )}
              {options.existing.map((workspace) => {
                const synced = lastSynced(workspace.last_synced_at, now);
                return (
                  <ChoiceTile
                    key={workspace.folder_id}
                    value={workspace.folder_id}
                    title={`Join “${workspace.folder_name}”`}
                    description={`${plural(workspace.counts.tickets, "ticket")} and ${plural(workspace.counts.documents, "Document")}, ${
                      synced
                        ? `last synced ${workspace.last_synced_by ? `from ${workspace.last_synced_by} ` : ""}${synced}`
                        : "last sync not recorded"
                    }.`}
                  />
                );
              })}
              {/* Starting would land in the folder Reconnect names, minus the merge. */}
              {!options.reconnect && (
                <ChoiceTile
                  value={START}
                  title="Start a separate Workspace"
                  description={`The Workspaces in your ${where} stay separate. You can’t merge them later.`}
                />
              )}
            </ChoiceTiles>
          </div>
        </SettingsSection>
      )}
      {options && startsAlone && (
        <SettingsSection
          focusTarget
          title={`Your ${where} has no Workspace yet`}
          caption="Start with this one, and your other computers join it later."
        >
          {null}
        </SettingsSection>
      )}
      <div className="sync-footer">
        <SettingsList>
          <SettingsListFooter
            actions={
              <>
                <Button
                  variant="ghost"
                  size="sm"
                  busy={busy}
                  onClick={() =>
                    void run(
                      syncApi.disconnect,
                      `disconnect from ${storage.full}`,
                    )
                  }
                >
                  Back
                </Button>
                <Button
                  size="sm"
                  disabled={!options}
                  busy={busy}
                  onClick={() =>
                    download
                      ? setConfirming(true)
                      : void run(
                          choice === RECONNECT
                            ? syncApi.reconnect
                            : syncApi.uploadWorkspace,
                          "start sync",
                        )
                  }
                >
                  {download
                    ? "Join…"
                    : choice === RECONNECT
                      ? "Reconnect"
                      : "Start syncing"}
                </Button>
              </>
            }
          >
            {download
              ? replaces
                ? `${replaces}. Backed up first.`
                : "A safety copy of this computer's Workspace is saved first."
              : s3
                ? "ticketd does not encrypt the files it puts in the bucket."
                : "Files in your Drive are readable, not encrypted."}
          </SettingsListFooter>
        </SettingsList>
      </div>
      {busy && (
        <p role="status" className="sync-status-line">
          Starting sync…
        </p>
      )}
      <Failure
        {...(readFailure && {
          onRetry: () => {
            setReadFailure(null);
            setAttempt((count) => count + 1);
          },
        })}
        {...(s3 &&
          readFailure?.action === "choose_another" && {
            actions: (
              <Button
                size="sm"
                variant="outline"
                onClick={() => setSwitching(true)}
              >
                Use another bucket…
              </Button>
            ),
          })}
      >
        {readFailure ?? failure}
      </Failure>
      {s3 ? (
        <DialogShell
          open={switching}
          onOpenChange={setSwitching}
          title="Use another bucket?"
          description="ticketd disconnects from this bucket so you can choose another bucket or profile. Nothing in the bucket or on this computer is deleted."
          primaryLabel="Use another bucket"
          primaryIcon={<Cloud />}
          blockedReason={null}
          size="sm"
          onSubmit={() => {
            setSwitching(false);
            void run(syncApi.disconnect, `disconnect from ${storage.full}`);
          }}
        >
          <dl className="sync-summary">
            <dt>On this computer</dt>
            <dd>This Workspace stays as it is</dd>
            <dt>In the bucket</dt>
            <dd>Your files stay, for your other computers</dd>
          </dl>
        </DialogShell>
      ) : (
        // One Google sign-in serves Files and sync, so the switch changes both.
        <UseAnotherAccountDialog
          open={switching}
          onOpenChange={setSwitching}
          account={status.account}
          sync="choosing"
          onConfirm={() => {
            setSwitching(false);
            void run(syncApi.switchAccount, "use another account");
          }}
        />
      )}
      {options && download && (
        // Replacing local data is destructive, reviewed like a restore: the
        // consequence first, then what changes, the safety net in the note
        // slot, and a primary named for the result (set BK-10).
        <DialogShell
          open={confirming}
          onOpenChange={setConfirming}
          title="Replace this Workspace?"
          description={
            status.s3
              ? `Downloads “${download.folder_name}” from S3 using ${account}.`
              : `Downloads “${download.folder_name}” from Drive.`
          }
          primaryLabel="Replace Workspace"
          primaryIcon={<DesktopIcon name="Download" size={14} />}
          primaryVariant="destructive"
          footerNote="A safety backup is saved first."
          blockedReason={null}
          size="sm"
          onSubmit={() => {
            setConfirming(false);
            void run(async () => {
              await drainSubAgentLinkWrites(chatClient);
              let replaced;
              try {
                replaced = await syncApi.downloadWorkspace(download.folder_id);
              } catch (reason) {
                // The replacement is installed even though it could not load,
                // so nothing from the old Workspace may stay on screen.
                if (
                  toFailure(reason).code === "installed_workspace_unavailable"
                )
                  void onReplaced();
                throw reason;
              }
              onDownloaded(
                replaced.safety_backup ?? null,
                replaced.sync_warning,
              );
              void onReplaced();
              return replaced;
            }, "replace this Workspace");
          }}
        >
          <Alert tone="attention" role="note">
            <AlertTitle>
              This replaces everything in the local Workspace
            </AlertTitle>
            <AlertDescription>
              The Workspace from {place} takes its place. What is here now is
              kept only in the safety backup.
            </AlertDescription>
          </Alert>
          <dl className="sync-summary">
            {status.s3 && (
              <>
                <dt>Storage</dt>
                <dd className="wrap-anywhere">
                  {`s3://${status.s3.bucket}/${status.s3.prefix}${download.folder_id}`}
                </dd>
              </>
            )}
            <dt>From {place}</dt>
            <dd>{contents(download.counts)}</dd>
            <dt>Replaced here</dt>
            <dd>{contents(options.local)}</dd>
            {!s3 && (
              <>
                <dt>Uploads</dt>
                <dd>Your Uploads folder is never touched</dd>
              </>
            )}
          </dl>
        </DialogShell>
      )}
    </>
  );
}

/** Step 4: the first upload or download, with its progress and no way back. */
export function FirstSync({
  status,
  progress,
}: {
  status: SyncStatus;
  progress: NonNullable<SyncStatus["first_sync"]>;
}) {
  const upload = progress.direction === "upload";

  const s3 = status.provider === "s3";
  // Where the files are, named with the Workspace's own folder.
  const where =
    status.folder && status.account
      ? `${upload ? "To" : "From"} “${status.folder.name}” in ${
          s3 && status.s3
            ? `bucket ${status.s3.bucket}`
            : `${status.account}’s Drive`
        }`
      : status.account;
  return (
    <div className="sync-block">
      <SettingsList>
        <SettingsRow
          leading={
            <SettingsRowTile>
              <DesktopIcon name={upload ? "Upload" : "Download"} size={18} />
            </SettingsRowTile>
          }
          title={
            <span role="status">
              {progress.total
                ? `${upload ? "Uploading" : "Downloading"} ${progress.done} of ${progress.total} files`
                : "Preparing…"}
            </span>
          }
          description={where}
          // The 64px bar beside the words that count it (set SR-09). Until
          // the files are counted there is no share to show.
          trailing={
            progress.total ? (
              <Progress
                aria-label={upload ? "First upload" : "First download"}
                value={progress.done}
                max={Math.max(progress.total, 1)}
              />
            ) : null
          }
        />
        <SettingsListFooter>
          {upload
            ? "You can keep working. Everything is already saved on this computer."
            : "What was here before is kept as a restore point in Backups & export."}
        </SettingsListFooter>
      </SettingsList>
    </div>
  );
}
