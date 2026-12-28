import { useEffect, useRef, useState } from "react";
import { ExternalLink, Unlink } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { ChoiceTile, ChoiceTiles } from "@/components/ui/choice-tiles";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { FieldError } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useCopy } from "@/components/ui/use-copy";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsLink } from "@/features/settings/layout/SettingsLink";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { StorageMark } from "@/features/settings/pictures";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { s3Api, type S3FolderLinks } from "@/lib/s3-api";
import {
  SYNC_MIN_POLL_SECS,
  syncApi,
  type SyncSettings as Settings,
  type SyncSettingsChange,
  type SyncStatus,
} from "@/lib/sync-api";
import { useNow } from "@/lib/use-now";
import { SyncFailure as Failure } from "./SyncFailure";
import { RailIcon, RailStep } from "./SyncRail";
import { storageName } from "./storage-name";
import {
  recoveryCopy,
  statusRow,
  workspaceSyncNeedsReview,
} from "./sync-recovery";
import { useSyncStatus } from "./sync-status";
import {
  useOpenSyncFolder,
  workspaceSyncBinding,
} from "./use-open-sync-folder";
import { useCommand } from "./use-sync-command";
import "@/features/settings/settings.css";
import "./sync.css";

/**
 * Settings › Workspace sync once this Workspace syncs: the four-stop connected rail
 * (this computer, storage and disconnect, folder/place, and status/recovery) followed by
 * the sync options.
 */
export function SyncConnected({
  status,
  onSettings,
}: {
  status: SyncStatus;
  onSettings?: ((settings: Settings) => void) | undefined;
}) {
  const [renaming, setRenaming] = useState(false);
  // This computer's name and the options, read once and kept here: Rename… and the
  // Options both write them.
  const [settings, setSettings] = useState<Settings | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  useEffect(() => {
    let current = true;
    syncApi
      .settings()
      .then((read) => {
        if (current) setSettings(read);
      })
      .catch((reason: unknown) => {
        if (current)
          setFailure(describeFailure(reason, "read the sync settings"));
      });
    return () => {
      current = false;
    };
  }, []);
  const updateSettings = (next: Settings) => {
    setSettings(next);
    onSettings?.(next);
  };
  return (
    <>
      <ol className="sync-rail" aria-label="Workspace sync">
        <RailStep
          number={1}
          setting="Computers"
          state="done"
          icon={<RailIcon name="Monitor" />}
          title={settings?.desktop_name ?? "This computer"}
          answer={
            settings &&
            `New tickets here are T-${settings.device_code}1, T-${settings.device_code}2…`
          }
          action={
            <Button
              variant="ghost"
              size="sm"
              disabled={!settings}
              onClick={() => setRenaming(true)}
            >
              Rename…
            </Button>
          }
        />
        <StopSyncing status={status} />
        <Place key={workspaceSyncBinding(status)} status={status} />
        <StatusRow status={status} />
      </ol>
      {renaming && settings && (
        <RenameDialog
          settings={settings}
          onClose={() => setRenaming(false)}
          onRenamed={(next) => {
            setRenaming(false);
            updateSettings(next);
          }}
        />
      )}
      {failure && (
        <FailureAlert size="compact" failure={failure} className="mt-3" />
      )}
      <Options settings={settings} onSaved={updateSettings} />
    </>
  );
}

/** The one place a person looks for "is it working", and the fix when it is not. */
function StatusRow({ status }: { status: SyncStatus }) {
  const now = useNow();
  const { openReview } = useSyncStatus();
  const { busy, failure, run } = useCommand();
  const [disconnecting, setDisconnecting] = useState(false);
  const row = statusRow(status, now);
  const copy = recoveryCopy(status);
  // Retrying cannot help until the profile is changed back, so the way out the message
  // names comes first, and Retry is for a person who did that.
  const moved = status.recovery === "service_changed";
  const noCli = status.recovery === "cli_unavailable";
  const reviewing = workspaceSyncNeedsReview(status);
  const selfMending =
    status.recovery === "offline" || status.recovery === "rate_limited";
  const signIn = status.recovery === "authorization_expired";
  // A picked program is remembered for this computer, so sync tries again at once.
  const chooseProgram = async () => {
    const picked = await s3Api.chooseCli();
    if (!picked) return syncApi.status();
    return syncApi.recover();
  };
  const retry = (variant: "default" | "outline") => (
    <Button
      size="sm"
      variant={variant}
      busy={busy}
      onClick={() => void run(syncApi.recover, "sync")}
    >
      Retry
    </Button>
  );
  const fix = reviewing ? (
    <>
      {selfMending && retry("outline")}
      <Button size="sm" onClick={openReview}>
        Review
      </Button>
    </>
  ) : !copy ? null : moved ? (
    <>
      {retry("outline")}
      <Button size="sm" busy={busy} onClick={() => setDisconnecting(true)}>
        Disconnect…
      </Button>
    </>
  ) : noCli ? (
    <>
      {retry("outline")}
      <Button
        size="sm"
        busy={busy}
        onClick={() => void run(chooseProgram, "use that program")}
      >
        {copy.action}
      </Button>
    </>
  ) : selfMending ? (
    retry("outline")
  ) : (
    <Button
      size="sm"
      busy={busy}
      onClick={() =>
        void run(
          syncApi.recover,
          copy.action === "Retry" ? "sync" : copy.action.toLowerCase(),
        )
      }
    >
      {busy && copy.working ? copy.working : copy.action}
      {signIn && <ExternalLink aria-hidden="true" />}
    </Button>
  );
  return (
    <>
      <RailStep
        number={4}
        state={
          row.tone === "attention"
            ? "attention"
            : row.tone === "neutral"
              ? "quiet"
              : "done"
        }
        {...(row.tone !== "attention" && {
          icon: (
            <RailIcon
              name={
                status.recovery
                  ? "CloudOff"
                  : row.tone === "positive"
                    ? "Check"
                    : "RefreshCw"
              }
            />
          ),
        })}
        live={status.recovery ? "alert" : "status"}
        title={row.tone === "positive" ? "In sync" : row.label}
        answer={
          status.recovery || reviewing
            ? row.description
            : row.description.split(" · ")[0]
        }
        action={
          fix ?? (
            <Button
              variant="ghost"
              size="sm"
              busy={busy}
              onClick={() => void run(syncApi.syncNow, "check for changes")}
            >
              <DesktopIcon name="RefreshCw" size="inherit" />
              {busy ? "Checking…" : "Check now"}
            </Button>
          )
        }
      >
        {failure && <Failure>{failure}</Failure>}
      </RailStep>
      {moved && (
        <DisconnectDialog
          status={status}
          open={disconnecting}
          onOpenChange={setDisconnecting}
          onConfirm={() => {
            setDisconnecting(false);
            void run(
              syncApi.disconnect,
              `disconnect from ${storageName(status.provider).full}`,
            );
          }}
        />
      )}
    </>
  );
}

/**
 * Where the Workspace lives, as the third stop of the rail: the folder in Drive or the
 * `s3://` address, that its files are not encrypted, and one way to look at them (Drive,
 * the AWS console where the bucket is on AWS, otherwise the address to copy).
 */
function Place({ status }: { status: SyncStatus }) {
  const [links, setLinks] = useState<S3FolderLinks | null>(null);
  const { open, failure } = useOpenSyncFolder(status);
  const { copied, error, copy } = useCopy();
  const s3 = status.s3;
  const folder = status.folder?.name;
  const hasFolder = status.folder !== null;
  useEffect(() => {
    if (!s3 || !hasFolder) return;
    let current = true;
    s3Api
      .folderLinks()
      .then((read) => {
        if (current) setLinks(read);
      })
      .catch(() => {
        // The address is still on the stop; only the shortcut is missing.
      });
    return () => {
      current = false;
    };
  }, [s3, hasFolder]);
  let action = null;
  if (!s3) {
    action = (
      <SettingsLink disabled={!hasFolder} onClick={() => open("open Drive")}>
        Open in Drive
      </SettingsLink>
    );
  } else if (links?.console) {
    action = (
      <SettingsLink onClick={() => open("open the AWS console")}>
        Open in AWS console
      </SettingsLink>
    );
  } else if (links) {
    action = (
      <SettingsLink onClick={() => void copy("address", links.address)}>
        {copied ? "Copied" : "Copy s3:// address"}
      </SettingsLink>
    );
  }
  return (
    <RailStep
      number={3}
      state="done"
      icon={<RailIcon name="Folder" />}
      title={folder ?? "Not created yet"}
      answer={
        s3
          ? `s3://${s3.bucket}/${s3.prefix} · Readable files, not encrypted by ticketd.`
          : "Readable files, not encrypted."
      }
      action={action}
    >
      {(error || failure) && (
        <>
          {error && <p className="settings-hint">{error}</p>}
          <Failure>{failure}</Failure>
        </>
      )}
    </RailStep>
  );
}

/** Names this computer; the other computers read the new name from the device list. Mounted while it is open. */
function RenameDialog({
  settings,
  onClose,
  onRenamed,
}: {
  settings: Settings;
  onClose: () => void;
  onRenamed: (settings: Settings) => void;
}) {
  const [name, setName] = useState(settings.desktop_name);
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const next = name.trim();
  const blocked = !next
    ? "Enter a name for this computer."
    : next.length > 100
      ? "Use a shorter name."
      : null;
  async function rename() {
    if (next === settings.desktop_name) {
      onClose();
      return;
    }
    setSaving(true);
    setFailure(null);
    try {
      onRenamed(
        await syncApi.setSettings({
          desktop_name: next,
          poll_interval_secs: settings.poll_interval_secs,
          attachment_download: settings.attachment_download,
        }),
      );
    } catch (reason) {
      setFailure(describeFailure(reason, "rename this computer"));
      setSaving(false);
    }
  }
  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open && !saving) onClose();
      }}
      size="sm"
      title="Rename this computer"
      description="Your other computers list it by this name."
      primaryLabel="Rename"
      blockedReason={blocked}
      busy={saving}
      error={failure && <FailureAlert size="compact" failure={failure} />}
      onSubmit={() => void rename()}
    >
      <Label htmlFor="sync-computer-name">Name</Label>
      <Input
        id="sync-computer-name"
        className="mt-2"
        value={name}
        onChange={(event) => {
          setName(event.target.value);
          setFailure(null);
        }}
      />
    </DialogShell>
  );
}

/** A save-on-blur field's caption: being saved, just saved, or why not. */
type FieldNote =
  | { kind: "saving" }
  | { kind: "saved" }
  | { kind: "not_saved" }
  | { kind: "invalid"; text: string }
  | null;

/**
 * The control and its one caption line under it, reserved so nothing moves:
 * "Saving…", "Saved" for two seconds, or the field's own error (set ST-32).
 */
function SavedField({
  id,
  note,
  children,
}: {
  id: string;
  note: FieldNote;
  children: React.ReactNode;
}) {
  return (
    <div className="sync-field">
      <div className="sync-field-control">{children}</div>
      {note?.kind === "invalid" ? (
        <FieldError id={`${id}-error`}>{note.text}</FieldError>
      ) : (
        <p className="sync-field-note" role="status">
          {note?.kind === "saving"
            ? "Saving…"
            : note?.kind === "not_saved"
              ? "Not saved"
              : note
                ? "Saved"
                : ""}
        </p>
      )}
    </div>
  );
}

/** How often to look for changes, and whether files from other computers download at once. Both save as soon as they change. */
function Options({
  settings: saved,
  onSaved,
}: {
  settings: Settings | null;
  onSaved: (settings: Settings) => void;
}) {
  // What is typed, until it is saved or given up; otherwise the value in force.
  const [draft, setDraft] = useState<string | null>(null);
  const [failure, setFailure] = useState<{
    failure: FailureDescription;
    retry?: () => void;
  } | null>(null);
  const [note, setNote] = useState<FieldNote>(null);
  const fade = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(fade.current), []);
  const [saving, setSaving] = useState(false);
  const seconds = draft ?? String(saved?.poll_interval_secs ?? "");
  async function save(
    change: Partial<SyncSettingsChange>,
    field: "interval" | null,
  ) {
    if (!saved) return;
    setSaving(true);
    setFailure(null);
    if (field) {
      window.clearTimeout(fade.current);
      setNote({ kind: "saving" });
    }
    try {
      const next = await syncApi.setSettings({
        desktop_name: saved.desktop_name,
        poll_interval_secs: saved.poll_interval_secs,
        attachment_download: saved.attachment_download,
        ...change,
      });
      onSaved(next);
      setDraft(null);
      if (field) {
        setNote({ kind: "saved" });
        fade.current = window.setTimeout(() => setNote(null), 2000);
      }
    } catch (reason) {
      if (field) setNote({ kind: "not_saved" });
      setFailure({
        failure: describeFailure(reason, "save the sync settings"),
        retry: () => void save(change, field),
      });
    } finally {
      setSaving(false);
    }
  }
  function saveInterval() {
    const next = Number(seconds);
    if (!saved || next === saved.poll_interval_secs) {
      // The value in force is back: any refusal is over.
      setDraft(null);
      if (note?.kind === "invalid") setNote(null);
      return;
    }
    if (!Number.isInteger(next) || next < SYNC_MIN_POLL_SECS) {
      setNote({
        kind: "invalid",
        text: `Enter ${SYNC_MIN_POLL_SECS} seconds or more.`,
      });
      return;
    }
    void save({ poll_interval_secs: next }, "interval");
  }
  const disabled = !saved || saving;
  const invalid = note?.kind === "invalid";
  return (
    <SettingsSection title="Options">
      <SettingsList>
        <SettingsRow
          variant="top"
          title={<Label htmlFor="sync-interval">Check for changes every</Label>}
          description={`At least ${SYNC_MIN_POLL_SECS} seconds. Your own changes upload right after each save.`}
          trailing={
            <SavedField id="sync-interval" note={note}>
              {/* Text with a numeric keyboard: no spinner inside the field. */}
              <Input
                id="sync-interval"
                className="w-24 text-right"
                inputMode="numeric"
                value={seconds}
                disabled={disabled}
                aria-invalid={invalid || undefined}
                aria-describedby={
                  invalid
                    ? "sync-interval-unit sync-interval-error"
                    : "sync-interval-unit"
                }
                onChange={(event) => {
                  setDraft(event.target.value);
                  setFailure(null);
                  setNote(null);
                }}
                onBlur={saveInterval}
                onKeyDown={(event) => {
                  if (event.key === "Enter") event.currentTarget.blur();
                }}
              />
              <span id="sync-interval-unit" className="sync-field-unit">
                seconds
              </span>
            </SavedField>
          }
        />
        <SettingsRow
          variant="stacked"
          title="Files from your other computers"
          titleId="sync-attachments-label"
        >
          <ChoiceTiles
            aria-labelledby="sync-attachments-label"
            className="mt-2"
            value={saved?.attachment_download ?? ""}
            disabled={disabled}
            onValueChange={(value) =>
              void save(
                {
                  attachment_download: value as Settings["attachment_download"],
                },
                null,
              )
            }
          >
            <ChoiceTile
              value="automatic"
              title="Download automatically"
              description="Every file works offline"
            />
            <ChoiceTile
              value="on_open"
              title="Download when opened"
              description="Saves disk space"
            />
          </ChoiceTiles>
        </SettingsRow>
      </SettingsList>
      {failure && (
        <Failure {...(failure.retry && { onRetry: failure.retry })}>
          {failure.failure}
        </Failure>
      )}
    </SettingsSection>
  );
}

/** The storage stop of the rail: the connected account and a Disconnect action that deletes nothing. */
function StopSyncing({ status }: { status: SyncStatus }) {
  const { busy, failure, run } = useCommand();
  const [disconnecting, setDisconnecting] = useState(false);
  return (
    <RailStep
      number={2}
      setting="Stop syncing on this computer"
      state="done"
      icon={<StorageMark provider={status.provider} size={15} />}
      title={storageName(status.provider).full}
      answer={<span className="wrap-anywhere">{status.account}</span>}
      action={
        <Button
          variant="ghost"
          size="sm"
          busy={busy}
          onClick={() => setDisconnecting(true)}
        >
          Disconnect…
        </Button>
      }
    >
      {failure && <Failure>{failure}</Failure>}
      {disconnecting && (
        <DisconnectDialog
          status={status}
          open
          onOpenChange={setDisconnecting}
          onConfirm={() => {
            setDisconnecting(false);
            void run(
              syncApi.disconnect,
              `disconnect from ${storageName(status.provider).full}`,
            );
          }}
        />
      )}
    </RailStep>
  );
}

/** The confirmation of Disconnect, where the page offers it. */
function DisconnectDialog({
  status,
  open,
  onOpenChange,
  onConfirm,
}: {
  status: SyncStatus;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onConfirm: () => void;
}) {
  const folder = status.folder?.name;
  const s3 = status.provider === "s3";
  return (
    <DialogShell
      open={open}
      onOpenChange={onOpenChange}
      title="Disconnect this computer?"
      description="Sync stops on this computer. Nothing is deleted."
      primaryLabel="Disconnect"
      primaryIcon={<Unlink />}
      blockedReason={null}
      size="sm"
      onSubmit={onConfirm}
    >
      <dl className="sync-summary">
        <dt>On this computer</dt>
        <dd>This Workspace stays as it is</dd>
        <dt>{s3 ? "In the bucket" : "In Google Drive"}</dt>
        <dd>
          {folder ? `“${folder}” stays` : "Your files stay"}, for your other
          computers
        </dd>
        {!s3 && (
          <>
            <dt>Uploads</dt>
            <dd>Your Uploads folder stays as it is</dd>
          </>
        )}
      </dl>
    </DialogShell>
  );
}
