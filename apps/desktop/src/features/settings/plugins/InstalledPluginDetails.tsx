import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { StatusLabel } from "@/components/ui/status-label";
import { Switch } from "@/components/ui/switch";
import { Plug } from "@/features/settings/icons";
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
  type PluginProgram,
  type PluginRemoval,
  type PluginUpdateReview,
} from "@/lib/api/plugin-folders";
import { pluginsClient, type PluginConnector } from "@/lib/api/plugins";
import { workspaceClient } from "@/lib/api/workspace";

import {
  PluginFolderContents,
  PluginProgramWarning,
  type PluginComponentLinks,
} from "./PluginFolderContents";
import { PluginRemovalDialog } from "./PluginRemovalDialog";
import { folderConnectorRecovery } from "./folder-connector-recovery";
import { pluginByline } from "./plugin-folder-byline";
import { programCommand } from "./plugin-program-command";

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
}: {
  plugin: InstalledPlugin;
  connectors: PluginConnector[];
  hidden: boolean;
  componentLinks: (server: PluginFolderServer) => PluginComponentLinks;
  onBack: () => void;
  onChanged: (plugin?: InstalledPlugin) => void;
  onRemoved: () => void;
  onReviewChange: (open: boolean) => void;
}) {
  const [removal, setRemoval] = useState<PluginRemoval | null>(null);
  const [review, setReview] = useState<Review | null>(null);
  const [reviewOpen, setReviewOpen] = useState(false);
  const [reviewAgain, setReviewAgain] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [checkMessage, setCheckMessage] = useState<string | null>(null);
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
  const shownFailure = failure ?? firstStopped?.recovery.failure;

  async function run<T>(action: string, effect: () => Promise<T>) {
    setBusy(true);
    setFailure(null);
    setCheckMessage(null);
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
        const { id, revision } = review.update;
        stagedUpdate.current = null;
        try {
          updated = await pluginFoldersClient.approve(id);
        } catch (reason) {
          const installed = await pluginFoldersClient.list().catch(() => []);
          const applied = installed.find(
            (entry) =>
              entry.folder.name === plugin.folder.name &&
              entry.origin === plugin.origin &&
              entry.revision === revision &&
              !entry.changes_pending,
          );
          if (!applied) {
            void pluginFoldersClient.cancel(id).catch(() => undefined);
            setReviewAgain(true);
            throw reason;
          }
          updated = applied;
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

  return (
    <SettingsDrillIn
      parent="plugins"
      label={plugin.folder.display_name}
      icon={Plug}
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
          : plugin.changes_pending
            ? "Its files changed. It stays off until you approve the changes."
            : (firstStopped?.recovery.message ?? pluginByline(plugin.folder))
      }
      onBack={onBack}
      hidden={hidden}
      scrollTitleIntoView
      headerAction={
        plugin.removal_pending ? null : plugin.changes_pending ? (
          <Button
            type="button"
            size="sm"
            disabled={busy}
            onClick={(event) => void reviewUpdate(event.currentTarget)}
          >
            Review changes…
          </Button>
        ) : firstStopped ? (
          <Button
            type="button"
            size="sm"
            disabled={busy}
            onClick={() =>
              tryAgain(firstStopped.connector, firstStopped.recovery.action)
            }
          >
            <DesktopIcon name="RefreshCw" />
            Try again
          </Button>
        ) : (
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => {
              void run("look for plugin updates", async () => {
                const updated = (await pluginFoldersClient.list()).find(
                  (folder) => folder.folder.name === plugin.folder.name,
                );
                onChanged(updated);
                if (updated && !updated.changes_pending)
                  setCheckMessage("No changes found.");
              });
            }}
          >
            Look for updates
          </Button>
        )
      }
    >
      {!reviewOpen && shownFailure && (
        <div className="plugin-detail-failure">
          <FailureAlert size="compact" failure={shownFailure} />
        </div>
      )}
      {checkMessage && (
        <p role="status" className="text-sm text-muted-foreground">
          {checkMessage}
        </p>
      )}
      <PluginFolderContents
        folder={plugin.folder}
        origin={plugin.origin}
        stopped={plugin.changes_pending}
        componentLinks={componentLinks}
      />
      {!plugin.removal_pending && (
        <SettingsSection title="Updates">
          <SettingsList>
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
            {stoppedConnectors.slice(1).map(({ connector, recovery }) => (
              <SettingsRow
                key={connector.id}
                title={connector.name}
                description={recovery.message}
                trailing={
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={busy}
                    onClick={() => tryAgain(connector, recovery.action)}
                  >
                    Try again
                  </Button>
                }
              />
            ))}
            <SettingsListFooter
              actions={
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={busy}
                  onClick={() => {
                    void run("open the plugin folder", () =>
                      workspaceClient.reveal(plugin.origin),
                    );
                  }}
                >
                  Show folder
                </Button>
              }
            >
              {plugin.development
                ? "Development mode is on for this folder. Changes run without another approval."
                : "ticketd stops this plugin when its files change, until you approve them."}
            </SettingsListFooter>
          </SettingsList>
        </SettingsSection>
      )}
      <div className="flex justify-end">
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
      </div>
      {removal && (
        <PluginRemovalDialog
          plugin={plugin}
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
          size="md"
          title={
            "update" in review
              ? `Approve changes to ${plugin.folder.display_name}?`
              : `${review.development ? "Turn on" : "Turn off"} development mode?`
          }
          description={
            "update" in review
              ? "What was connected starts again. New and changed tools start blocked."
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
          error={failure && <FailureAlert size="compact" failure={failure} />}
          onSubmit={confirm}
        >
          {"update" in review && <PluginChanges review={review.update} />}
        </DialogShell>
      )}
    </SettingsDrillIn>
  );
}

function PluginChanges({ review }: { review: PluginUpdateReview }) {
  const { changed_files: changed, servers } = review.changes;
  const programs = servers.flatMap(({ command }) => command?.after ?? []);
  return (
    <div className="grid min-w-0 gap-4" data-folder-review>
      {programs.length > 0 && <PluginProgramWarning programs={programs} />}
      <SettingsList>
        {servers.map((server) => (
          <SettingsRow
            key={server.name}
            title={server.name}
            description={
              <div className="grid gap-1">
                <NamedChanges
                  label="New tools · Blocked"
                  values={server.new_tools}
                />
                <NamedChanges
                  label="Changed tools · Blocked"
                  values={server.changed_tools}
                />
                <NamedChanges
                  label="Removed tools"
                  values={server.removed_tools}
                />
                <NamedChanges label="New hosts" values={server.added_hosts} />
                <NamedChanges
                  label="Removed hosts"
                  values={server.removed_hosts}
                />
                {server.command && <ProgramChanges {...server.command} />}
              </div>
            }
          />
        ))}
        <SettingsRow
          title={`${changed} ${changed === 1 ? "file" : "files"} changed`}
        />
      </SettingsList>
    </div>
  );
}

function NamedChanges({ label, values }: { label: string; values: string[] }) {
  if (!values.length) return null;
  return (
    <div>
      <span>{label}</span>
      <ul role="list" className="m-0 list-none p-0">
        {values.map((value) => (
          <li key={value}>
            <code className="break-all whitespace-pre-wrap font-mono">
              {value}
            </code>
          </li>
        ))}
      </ul>
    </div>
  );
}

function ProgramChanges({
  before,
  after,
}: {
  before: PluginProgram | null;
  after: PluginProgram | null;
}) {
  const previousCommand = before && programCommand(before);
  const nextCommand = after && programCommand(after);
  const previousFolder = before && (before.cwd ?? "./");
  const nextFolder = after && (after.cwd ?? "./");
  return (
    <>
      {previousCommand !== nextCommand && (
        <>
          <NamedChanges
            label="Previous command"
            values={previousCommand ? [previousCommand] : []}
          />
          <NamedChanges
            label="New command"
            values={nextCommand ? [nextCommand] : []}
          />
        </>
      )}
      {previousFolder !== nextFolder && (
        <>
          <NamedChanges
            label="Previous working folder"
            values={previousFolder ? [previousFolder] : []}
          />
          <NamedChanges
            label="New working folder"
            values={nextFolder ? [nextFolder] : []}
          />
        </>
      )}
    </>
  );
}
