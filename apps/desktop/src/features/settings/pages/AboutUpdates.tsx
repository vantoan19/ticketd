import { useId, useState } from "react";
import { Download, LoaderCircle, RefreshCw, RotateCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Progress } from "@/components/ui/progress";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { updateClient } from "@/features/updates/client";
import {
  initialUpdateState,
  useUpdates,
} from "@/features/updates/update-state";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useSyncStatus } from "@/features/sync/sync-status";
import { workspaceClient } from "@/lib/api/workspace";
import { APP_VERSION } from "@/lib/app-version";
import { relativeDateTime } from "@/lib/format";

export function AboutUpdates() {
  const updates = useUpdates();
  const state = updates?.snapshot ?? initialUpdateState;
  const syncing = useSyncStatus().status?.connection === "connected";
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const switchId = useId();
  const descriptionId = useId();

  async function act(what: string, run: () => Promise<unknown>) {
    setFailure(null);
    try {
      await run();
    } catch (reason) {
      setFailure(describeFailure(reason, what));
    }
  }

  let title = `ticketd ${APP_VERSION}`;
  let description = state.automatic
    ? "ticketd checks for updates once a day."
    : "ticketd only checks when you ask.";
  let checkLabel = "Check for updates";
  let checking = false;
  let releaseLink: { label: string; url: string } | undefined;
  switch (state.status) {
    case "unavailable":
      description = "This build can’t update itself.";
      break;
    case "checking":
      description = "Checking for updates…";
      checkLabel = "Checking…";
      checking = true;
      break;
    case "downloading":
      description = `Downloading and checking ticketd ${state.update.version}…`;
      checkLabel = "Downloading…";
      checking = true;
      break;
    case "closing_chats":
      title = `Updating to ticketd ${state.update.version}`;
      description = "Closing Chats…";
      checkLabel = "Closing Chats…";
      checking = true;
      break;
    case "installing":
      title = `Updating to ticketd ${state.update.version}`;
      description = "Installing…";
      checkLabel = "Installing…";
      checking = true;
      break;
    case "up_to_date":
      title += " is up to date";
      description = `Checked ${relativeDateTime(new Date(state.checked_at * 1000).toISOString())}`;
      break;
    case "check_failed":
      title = "Couldn’t check for updates";
      description = state.automatic
        ? "GitHub didn’t answer. ticketd tries again tomorrow."
        : "GitHub didn’t answer.";
      checkLabel = "Try again";
      break;
    case "download_failed":
      title = `Couldn’t update to ticketd ${state.update.version}`;
      description = state.error;
      checkLabel = "Try again";
      releaseLink = { label: "Download", url: state.update.release_url };
      break;
    case "manual_install":
      title = `ticketd ${state.update.version} is available`;
      description = "Download the .deb to update ticketd.";
      releaseLink = { label: "Download .deb", url: state.update.release_url };
      break;
    case "ready":
      title = `ticketd ${state.update.version} is ready`;
      // A format change never installs on quit (ADR 0019): the footer says what
      // it does to the Workspace, and leaves the moment to the person.
      description = state.update.upgrades_workspace
        ? `It upgrades your Workspace, and older versions can’t open it after.${
            syncing ? " Update your other computers too." : ""
          }`
        : state.install_on_quit
          ? "Downloaded and checked. It installs when ticketd restarts."
          : "Downloaded and checked. It installs when you choose Restart to update.";
      releaseLink = { label: "What’s new", url: state.update.release_url };
      break;
  }

  const release = releaseLink && (
    <Button
      variant={state.status === "manual_install" ? "outline" : "ghost"}
      size="compact"
      asChild
    >
      <a
        href={releaseLink.url}
        onClick={(event) => {
          event.preventDefault();
          void act("open the release", () =>
            workspaceClient.openLink(releaseLink.url),
          );
        }}
      >
        {state.status !== "ready" && (
          <Download data-icon="inline-start" aria-hidden="true" />
        )}
        {releaseLink.label}
      </a>
    </Button>
  );

  let action;
  if (state.status === "ready") {
    action = (
      <Button size="compact" onClick={() => updates?.openRestart(state.update)}>
        <RotateCw data-icon="inline-start" aria-hidden="true" />
        Restart to update
      </Button>
    );
  } else if (state.status === "manual_install") {
    action = release;
  } else if (state.status !== "unavailable") {
    action = (
      <Button
        variant="outline"
        size="compact"
        busy={checking}
        onClick={() => void act("check for updates", updateClient.check)}
      >
        <RefreshCw data-icon="inline-start" aria-hidden="true" />
        {checkLabel}
      </Button>
    );
  }

  return (
    <SettingsSection title="Updates">
      <SettingsList>
        {state.status !== "unavailable" && (
          <SettingsRow
            variant="top"
            title={
              <label htmlFor={switchId}>Check for updates automatically</label>
            }
            description="Once a day, from GitHub. Nothing about you or your Workspace is sent."
            descriptionId={descriptionId}
            trailing={
              <Switch
                id={switchId}
                aria-describedby={descriptionId}
                checked={state.automatic}
                disabled={saving}
                onCheckedChange={async (enabled) => {
                  if (!updates) return;
                  setSaving(true);
                  await act("save automatic update checks", () =>
                    updates.setAutomatic(enabled),
                  );
                  setSaving(false);
                }}
              />
            }
          />
        )}
        <SettingsListFooter actions={action}>
          <div className="flex flex-wrap items-center gap-x-2">
            <div className="min-w-0 wrap-anywhere" role="status">
              <div className="flex items-center gap-2 font-mono">
                {state.status === "ready" && <StatusDot tone="unread" />}
                <span>{title}</span>
              </div>
              {state.status === "downloading" && state.percent === null ? (
                <div className="flex items-center gap-2">
                  <LoaderCircle
                    className="size-3.5 shrink-0 animate-spin"
                    aria-hidden="true"
                  />
                  <span>{description}</span>
                </div>
              ) : (
                <>
                  <div>{description}</div>
                  {state.status === "downloading" && state.percent !== null && (
                    <div className="mt-1 flex items-center gap-2">
                      <Progress
                        aria-label="Download progress"
                        value={state.percent}
                      />
                      <span className="tabular-nums">{state.percent}%</span>
                    </div>
                  )}
                </>
              )}
            </div>
            {state.status !== "manual_install" && release}
          </div>
        </SettingsListFooter>
      </SettingsList>
      {failure && <FailureAlert size="compact" failure={failure} />}
    </SettingsSection>
  );
}
