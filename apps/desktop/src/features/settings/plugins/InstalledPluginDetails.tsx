import {
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { StatusLabel } from "@/components/ui/status-label";
import { Switch } from "@/components/ui/switch";
import { Package } from "@/features/settings/icons";
import { LogoMark } from "./PluginsPicture";
import { SettingsDrillIn } from "@/features/settings/layout/SettingsDrillIn";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  pluginFoldersClient,
  type InstalledPlugin,
  type PluginFolderServer,
  type PluginRemoval,
  type PluginUpdateReview,
} from "@/lib/api/plugin-folders";
import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";
import { workspaceClient } from "@/lib/api/workspace";
import { formatDay } from "@/lib/format";

import {
  PluginFolderContents,
  PluginFolderReview,
  type PluginComponentLinks,
} from "./PluginFolderContents";
import { PluginRemovalDialog } from "./PluginRemovalDialog";
import { folderConnectorRecovery } from "./folder-connector-recovery";
import { pluginCredit } from "./plugin-folder-byline";

type Review = { development: boolean } | { update: PluginUpdateReview };

export function InstalledPluginDetails({
  plugin,
  connectors,
  hidden,
  componentLinks,
  onBack,
  onChanged,
  onRemoved,
  onReviewChange,
  onChooseBundle,
}: {
  plugin: InstalledPlugin;
  connectors: PluginConnector[];
  hidden: boolean;
  componentLinks: (server: PluginFolderServer) => PluginComponentLinks;
  onBack: () => void;
  onChanged: (plugin?: InstalledPlugin) => void;
  onRemoved: () => void;
  onReviewChange: (open: boolean) => void;
  onChooseBundle: (button: HTMLButtonElement) => void;
}) {
  const [removal, setRemoval] = useState<PluginRemoval | null>(null);
  const [review, setReview] = useState<Review | null>(null);
  const [reviewOpen, setReviewOpen] = useState(false);
  const [reviewAgain, setReviewAgain] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const stagedUpdate = useRef<string | null>(null);
  const mounted = useRef(false);
  const cancelReview = useRef<HTMLButtonElement>(null);
  const focusReviewCancel = useRef(false);
  const reviewing = review !== null || busy || removal !== null;
  useEffect(() => {
    if (!reviewing) return;
    onReviewChange(true);
    return () => onReviewChange(false);
  }, [onReviewChange, reviewing]);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      const id = stagedUpdate.current;
      if (id) void pluginFoldersClient.cancel(id).catch(() => undefined);
    };
  }, []);
  useLayoutEffect(() => {
    if (busy || !focusReviewCancel.current) return;
    focusReviewCancel.current = false;
    cancelReview.current?.focus({ preventScroll: true });
  }, [busy, review]);
  const opener = useRef<HTMLElement | null>(null);
  const developmentSwitch = useRef<HTMLButtonElement>(null);
  const stoppedConnectors = connectors.flatMap((connector) => {
    const recovery = folderConnectorRecovery(connector);
    return recovery ? [{ connector, recovery }] : [];
  });
  const firstStopped = stoppedConnectors[0];
  // A person edits the folder in another app, so look again when they come back.
  const lookAgain = useEffectEvent(async () => {
    if (reviewing || hidden) return;
    const updated = (await pluginFoldersClient.list()).find(
      ({ folder }) => folder.name === plugin.folder.name,
    );
    if (
      mounted.current &&
      updated &&
      (updated.changes_pending !== plugin.changes_pending ||
        updated.approval_id !== plugin.approval_id)
    )
      onChanged(updated);
  });
  useEffect(() => {
    // The page keeps what it shows when the folder can’t be read.
    const look = () => void lookAgain().catch(() => undefined);
    window.addEventListener("focus", look);
    return () => window.removeEventListener("focus", look);
  }, []);
  const shownFailure = failure ?? firstStopped?.recovery.failure;

  async function run<T>(action: string, effect: () => Promise<T>) {
    setBusy(true);
    setFailure(null);
    try {
      return await effect();
    } catch (reason) {
      setFailure(describeFailure(reason, action));
      return undefined;
    } finally {
      setBusy(false);
    }
  }

  function showReview(next: Review, button: HTMLElement) {
    opener.current = button;
    setFailure(null);
    setReview(next);
    setReviewAgain(false);
    setReviewOpen(true);
  }

  async function reviewUpdate(button: HTMLElement) {
    const update = await run("prepare the plugin update", () =>
      pluginFoldersClient.prepareUpdate(plugin.folder.name),
    );
    if (!update) return;
    if (!mounted.current) {
      void pluginFoldersClient.cancel(update.id).catch(() => undefined);
      return;
    }
    stagedUpdate.current = update.id;
    // The dialog is already mounted when retrying an update review.
    focusReviewCancel.current = reviewAgain;
    showReview({ update }, button);
  }

  function confirm() {
    if (!review) return;
    if (reviewAgain) {
      const button = opener.current;
      if (button) void reviewUpdate(button);
      return;
    }
    void run("save the plugin approval", async () => {
      let updated: InstalledPlugin;
      if ("update" in review) {
        stagedUpdate.current = null;
        try {
          updated = await pluginFoldersClient.approve(review.update);
        } catch (reason) {
          setReviewAgain(true);
          throw reason;
        }
      } else {
        updated = await pluginFoldersClient.develop(
          plugin.folder.name,
          review.development,
        );
      }
      setReviewOpen(false);
      onChanged(updated);
    });
  }

  function cancel() {
    if (!review || busy) return;
    void run("cancel the plugin review", async () => {
      if (stagedUpdate.current)
        await pluginFoldersClient.cancel(stagedUpdate.current);
      stagedUpdate.current = null;
      setReviewOpen(false);
    });
  }

  function tryAgain(connector: PluginConnector, action: string) {
    void run(action, async () => {
      try {
        await pluginsClient.retryFolderConnector(connector.id);
      } finally {
        onChanged();
      }
    });
  }

  const canUpdateOrRetry = !plugin.removal_pending && !plugin.name_reserved;
  const canManageFolder = canUpdateOrRetry && !plugin.bundle;
  const chooseBundle = plugin.bundle && canUpdateOrRetry && (
    <Button
      type="button"
      variant="outline"
      size="sm"
      disabled={busy}
      onClick={(event) => onChooseBundle(event.currentTarget)}
    >
      Choose bundle…
    </Button>
  );
  const canRetry = firstStopped?.recovery.retry && !plugin.changes_pending;
  const changed = plugin.changed_at
    ? ` changed on ${formatDay(plugin.changed_at)}.`
    : " changed.";
  function openFolder() {
    void run("open the plugin folder", () =>
      workspaceClient.reveal(plugin.origin),
    );
  }
  const removeButton = (
    <Button
      type="button"
      variant="ghost"
      size="sm"
      disabled={busy}
      onClick={(event) => {
        opener.current = event.currentTarget;
        void run("review the plugin removal", async () => {
          setRemoval(
            await pluginFoldersClient.previewRemoval(plugin.folder.name),
          );
        });
      }}
    >
      {plugin.removal_pending ? "Finish removal…" : "Remove plugin…"}
    </Button>
  );
  return (
    <SettingsDrillIn
      parent="plugins"
      label={plugin.folder.display_name}
      icon={Package}
      iconContent={
        <LogoMark
          logo={plugin.logos?.plugin}
          fallback={<Package size={20} />}
        />
      }
      titleAccessory={
        (plugin.changes_pending || firstStopped) && (
          <StatusLabel tone="attention">
            {plugin.changes_pending ? "Stopped" : firstStopped?.recovery.status}
          </StatusLabel>
        )
      }
      lede={
        plugin.removal_pending
          ? "Finish removing this plugin. Its programs and connectors are stopped."
          : plugin.name_reserved
            ? "The plugin name is now reserved. You can remove the plugin below."
            : plugin.changes_pending
              ? plugin.bundle
                ? `Its installed files${changed} Choose a trusted bundle to restore the plugin.`
                : `Its files${changed} It stays off until you approve the changes.`
              : (firstStopped?.recovery.message ?? pluginCredit(plugin.folder))
      }
      onBack={onBack}
      hidden={hidden}
      scrollTitleIntoView
      headerAction={
        !canUpdateOrRetry ? null : plugin.changes_pending && !plugin.bundle ? (
          <Button
            type="button"
            size="sm"
            disabled={busy}
            onClick={(event) => void reviewUpdate(event.currentTarget)}
          >
            Review changes…
          </Button>
        ) : canRetry ? (
          <Button
            type="button"
            size="sm"
            disabled={busy}
            onClick={() =>
              tryAgain(firstStopped.connector, firstStopped.recovery.action)
            }
          >
            <DesktopIcon name="RefreshCw" size={14} />
            Try again
          </Button>
        ) : plugin.bundle ? (
          chooseBundle
        ) : (
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={openFolder}
          >
            <DesktopIcon name="FolderOpen" size={14} />
            Open folder
          </Button>
        )
      }
    >
      {!reviewOpen && shownFailure && (
        <div className="plugin-detail-failure">
          <FailureAlert size="compact" failure={shownFailure} />
        </div>
      )}
      <PluginFolderContents
        folder={plugin.folder}
        origin={plugin.origin}
        bundle={plugin.bundle}
        development={plugin.development}
        bundleAction={canRetry && chooseBundle}
        allowBundleReplacement={!plugin.name_reserved}
        stopped={plugin.changes_pending}
        lastMessage={(server) =>
          connectors.find(({ server_name }) => server_name === server.name)
            ?.program_last_message
        }
        componentLinks={componentLinks}
        logos={plugin.logos}
        controls={
          <>
            {canManageFolder && (
              <SettingsRow
                title="Development mode"
                description="Keep running when files in this folder change. For plugins you’re writing."
                trailing={
                  <Switch
                    ref={developmentSwitch}
                    size="compact"
                    aria-label="Development mode"
                    checked={plugin.development}
                    disabled={busy}
                    onCheckedChange={(enabled) => {
                      const button = developmentSwitch.current;
                      if (button) showReview({ development: enabled }, button);
                    }}
                  />
                }
              />
            )}
            <SettingsListFooter actions={removeButton}>
              {canManageFolder &&
                (plugin.development
                  ? "Development mode is on for this folder. Changes run without another approval."
                  : "ticketd stops it if its files change, until you approve them.")}
            </SettingsListFooter>
          </>
        }
      />
      {canUpdateOrRetry && stoppedConnectors.length > 1 && (
        <SettingsSection title="Also stopped">
          <SettingsList>
            {stoppedConnectors.slice(1).map(({ connector, recovery }) => (
              <SettingsRow
                key={connector.id}
                title={connector.name}
                description={recovery.message}
                trailing={
                  recovery.retry ? (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={busy}
                      onClick={() => tryAgain(connector, recovery.action)}
                    >
                      Try again
                    </Button>
                  ) : (
                    <StatusLabel tone="attention">
                      {recovery.status}
                    </StatusLabel>
                  )
                }
              />
            ))}
          </SettingsList>
        </SettingsSection>
      )}
      {removal && (
        <PluginRemovalDialog
          plugin={plugin}
          connectorName={connectors[0]?.name}
          initial={removal}
          returnFocus={opener}
          onClose={() => setRemoval(null)}
          onChanged={onChanged}
          onRemoved={onRemoved}
        />
      )}
      {review && (
        <DialogShell
          open={reviewOpen}
          onOpenChange={(open) => {
            if (!open) cancel();
          }}
          onExitComplete={() => setReview(null)}
          returnFocus={opener}
          initialFocus="cancel"
          cancelRef={cancelReview}
          size="sm"
          primaryIcon={
            "update" in review &&
            !reviewAgain && <DesktopIcon name="Check" size={14} />
          }
          title={
            "update" in review
              ? `Approve the changes to ${plugin.folder.display_name}?`
              : `${review.development ? "Turn on" : "Turn off"} development mode?`
          }
          description={
            "update" in review
              ? "It stays stopped until you do."
              : review.development
                ? "Program code runs from this folder as you. Future edits can run without another approval."
                : "ticketd will check this folder again and stop the plugin if its files changed."
          }
          blockedReason={null}
          primaryLabel={
            "update" in review
              ? reviewAgain
                ? "Review again"
                : "Approve changes"
              : review.development
                ? "Turn on"
                : "Turn off"
          }
          busy={busy}
          footerLeading={
            "update" in review && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                data-folder-review-choice
                disabled={busy}
                onClick={openFolder}
              >
                <DesktopIcon
                  name="FolderOpen"
                  size={14}
                  data-icon="inline-start"
                />
                Open folder
              </Button>
            )
          }
          error={failure && <FailureAlert size="compact" failure={failure} />}
          onSubmit={confirm}
        >
          {"update" in review && (
            <PluginFolderReview
              folder={review.update.folder}
              logos={review.update.logos}
              changes={{
                ...review.update.changes,
                previous: review.update.changes.previous ?? plugin.folder,
                installed: plugin.folder,
                changedAt: plugin.changed_at,
              }}
            />
          )}
        </DialogShell>
      )}
    </SettingsDrillIn>
  );
}
