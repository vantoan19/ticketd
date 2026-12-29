import { useEffect, useState } from "react";
import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { FailureDetails } from "@/components/ui/failure-alert";
import { RevealButton } from "@/components/ui/reveal-button";
import { Skeleton } from "@/components/ui/skeleton";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { SyncProvider } from "@/lib/sync-api";
import { syncReview } from "@/lib/sync-review-api";
import { SyncFailure as Failure } from "./SyncFailure";
import { SyncConnected } from "./SyncConnected";
import { RailStep, SyncMap } from "./SyncRail";
import { useComputers } from "./use-computers";
import { storageName } from "./storage-name";
import { placeOf } from "./sync-words";
import {
  Choose,
  FirstSync,
  StartOrJoin,
  WhereItSyncs,
  type SetupIntent,
} from "./SyncSetup";
import { isSyncConnectedView, useSyncStatus } from "./sync-status";
import "@/features/settings/settings.css";
import "./sync.css";

/** One row in the shape of the Connect and Connected rows, while the status is read. */
function StatusSkeleton() {
  return (
    <div className="sync-block" role="status" aria-label="Reading Google Drive">
      <SettingsList>
        <SettingsRow
          leading={<Skeleton className="size-10" />}
          title={<Skeleton className="h-5 w-40" />}
          description={<Skeleton className="mt-1 h-4 w-72 max-w-full" />}
          trailing={<Skeleton className="h-8 w-40" />}
        />
      </SettingsList>
    </div>
  );
}

/** Settings › Workspace sync, for Google Drive: setup until this Workspace syncs, then its settings. The page shell supplies the title. */
export function SyncSettings({
  onReplaced,
  setupProvider,
}: {
  setupProvider?: SyncProvider | undefined;
  /** Called after a download replaced this Workspace, to drop what described the old one. */
  onReplaced: () => Promise<void>;
}) {
  const { status } = useSyncStatus();
  const computers = useComputers(status);
  const [downloaded, setDownloaded] = useState<{
    safetyBackup: string | null;
    syncWarning: string | undefined;
  }>();
  // What step 1 of setup said, kept while the person signs in and chooses.
  const [intent, setIntent] = useState<SetupIntent | null>(null);
  const [step, setStep] = useState<1 | 2>(1);
  const [way, setWay] = useState<SetupIntent | null>(null);
  const [storage, setStorage] = useState<SyncProvider>(
    setupProvider ?? "google_drive",
  );
  const [switching, setSwitching] = useState(false);
  const [step2Busy, setStep2Busy] = useState(false);
  const [choosingBusy, setChoosingBusy] = useState(false);
  const [prevSetupProvider, setPrevSetupProvider] = useState(setupProvider);
  if (setupProvider !== prevSetupProvider) {
    setPrevSetupProvider(setupProvider);
    if (setupProvider) setStorage(setupProvider);
  }
  // Setup is over once this Workspace is connected: a later setup (after Disconnect) asks
  // again. Back from step 3 never reaches here, so it keeps the choice.
  const connected = status?.connection === "connected";
  const [wasConnected, setWasConnected] = useState(false);
  if (connected !== wasConnected) {
    setWasConnected(connected);
    if (connected) setIntent(null);
    setWay(null);
    setStep(1);
    setSwitching(false);
    setStep2Busy(false);
    setChoosingBusy(false);
  }
  const choosing = status?.connection === "choosing";
  const at: 1 | 2 | 3 | 4 = connected ? 4 : choosing ? 3 : step;
  const [prevAt, setPrevAt] = useState<1 | 2 | 3 | 4>(at);
  if (at !== prevAt) {
    setPrevAt(at);
    if (at === 1) setWay(null);
    setStep2Busy(false);
    setChoosingBusy(false);
  }
  if (!status) {
    return (
      <div className="settings-sync">
        <SyncMap
          status={null}
          name={computers.settings?.desktop_name}
          others={null}
          provider={null}
          way={null}
        />
        <ol className="sync-rail" aria-label="Sync setup">
          <RailStep number={1} state="next" title="Start or join" />
          <RailStep number={2} state="next" title="Where it syncs" />
          <RailStep number={3} state="next" title="Choose a Workspace" />
          <RailStep number={4} state="next" title="In sync" />
        </ol>
        <StatusSkeleton />
      </div>
    );
  }
  const words = storageName(status.provider);
  return (
    <div className="settings-sync">
      <SyncMap
        status={status}
        name={computers.settings?.desktop_name}
        others={computers.others}
        devicesError={computers.devicesError}
        provider={at === 1 ? null : at === 2 ? storage : status.provider}
        way={connected ? null : choosing ? way : (intent ?? way)}
      />
      {/* A warning about the replacement is visible even during the first sync. */}
      {downloaded && (downloaded.syncWarning || !status.first_sync) && (
        <Replaced
          safetyBackup={
            downloaded.safetyBackup ? plainPath(downloaded.safetyBackup) : null
          }
          syncWarning={downloaded.syncWarning}
        />
      )}
      {/* What stopped a first sync is shown with its action, not as progress standing still. */}
      {isSyncConnectedView(status) ? (
        <SyncConnected
          status={status}
          settings={computers.settings}
          settingsFailure={computers.settingsFailure}
          onSettings={computers.setSettings}
        />
      ) : (
        <ol className="sync-rail" aria-label="Sync setup">
          <RailStep
            number={1}
            state={at === 1 ? "now" : "done"}
            title={
              at === 1
                ? "Start or join"
                : at > 2 || !intent
                  ? (computers.settings?.desktop_name ?? "This computer")
                  : intent === "start"
                    ? "Start with this Workspace"
                    : "Join from another computer"
            }
            action={
              at === 2 && (
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={step2Busy}
                  onClick={() => setStep(1)}
                >
                  Change
                </Button>
              )
            }
          >
            {at === 1 && (
              <StartOrJoin
                intent={intent}
                onIntent={setIntent}
                onShown={setWay}
                onContinue={() => setStep(2)}
              />
            )}
          </RailStep>
          <RailStep
            number={2}
            state={at === 2 ? "now" : at > 2 ? "done" : "next"}
            title={at > 2 ? words.full : "Where it syncs"}
            answer={
              at > 2 &&
              [status.account, status.s3?.bucket].filter(Boolean).join(" · ")
            }
            action={
              choosing && (
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={choosingBusy}
                  onClick={() => setSwitching(true)}
                >
                  {status.provider === "s3"
                    ? "Use another bucket…"
                    : "Use another account…"}
                </Button>
              )
            }
          >
            {at === 2 && (
              <WhereItSyncs
                key={setupProvider}
                setupProvider={storage}
                onStorage={setStorage}
                onBusyChange={setStep2Busy}
                onBack={() => setStep(1)}
              />
            )}
          </RailStep>
          <RailStep
            number={3}
            state={at === 3 ? "now" : at > 3 ? "done" : "next"}
            title={
              at > 3 && status.folder
                ? status.folder.name
                : "Choose a Workspace"
            }
          >
            {choosing && (
              <Choose
                // Another account has other storage: nothing read, chosen or confirmed for the old one stays.
                key={`${status.provider}:${status.account}`}
                status={status}
                intent={intent}
                switching={switching}
                onSwitching={setSwitching}
                onShown={setWay}
                onBusyChange={setChoosingBusy}
                onDownloaded={(safetyBackup, syncWarning) =>
                  setDownloaded({ safetyBackup, syncWarning })
                }
                onReplaced={onReplaced}
              />
            )}
          </RailStep>
          <RailStep
            number={4}
            state={at === 4 ? "now" : "next"}
            title={at === 4 ? "" : "In sync"}
          >
            {status.first_sync && (
              <FirstSync status={status} progress={status.first_sync} />
            )}
          </RailStep>
        </ol>
      )}
    </div>
  );
}

/** A path without Windows' internal `\\?\` prefix, which no person or file manager uses. */
const plainPath = (path: string) =>
  path.replace(/^\\\\\?\\(UNC\\)?/, (_, unc?: string) => (unc ? "\\\\" : ""));

/** Says where the Workspace a download replaced was kept, if one existed: its file's name, and a way to it. */
function Replaced({
  safetyBackup,
  syncWarning,
}: {
  safetyBackup: string | null;
  syncWarning: string | undefined;
}) {
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const { status } = useSyncStatus();
  const place = placeOf(status?.provider ?? "google_drive");
  // The confirmation counted every file in the storage; one that turned out
  // unreadable did not arrive. The replaced Workspace started with no notices,
  // so its unread ones of that kind are this download's.
  const [skipped, setSkipped] = useState(0);
  const downloading = !status || status.first_sync !== null;
  const syncedAt = status?.last_synced_at;
  useEffect(() => {
    if (downloading) return;
    let current = true;
    syncReview
      .notices()
      .then((notices) => {
        if (current)
          setSkipped(
            notices.filter(
              (notice) => notice.kind === "unreadable_file" && !notice.read,
            ).length,
          );
      })
      .catch(() => {
        // The Inbox still lists them; this line only points there.
      });
    return () => {
      current = false;
    };
    // Read again after each sync run: a file that reads now takes its notice back.
  }, [downloading, syncedAt]);
  return (
    <div className="sync-block">
      <Alert role="status" flat tone={syncWarning ? "attention" : "neutral"}>
        <AlertTitle>This Workspace was replaced</AlertTitle>
        {(safetyBackup || syncWarning || skipped > 0) && (
          <AlertDescription>
            {safetyBackup && (
              <>
                A safety backup of the Workspace this computer had before is
                kept.
              </>
            )}
            {syncWarning && (
              <p>The final save to disk could not be confirmed.</p>
            )}
            {skipped > 0 && (
              <span>
                {skipped === 1
                  ? `1 file in ${place} could not be read and was skipped.`
                  : `${skipped} files in ${place} could not be read and were skipped.`}{" "}
                See Inbox.
              </span>
            )}
          </AlertDescription>
        )}
        {(safetyBackup || syncWarning) && (
          <AlertActions>
            {safetyBackup && (
              <RevealButton path={safetyBackup} onFailure={setFailure} />
            )}
            {syncWarning && <FailureDetails details={syncWarning} />}
          </AlertActions>
        )}
        <Failure>{failure}</Failure>
      </Alert>
    </div>
  );
}
