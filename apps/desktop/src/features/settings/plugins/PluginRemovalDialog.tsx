import { useState, type RefObject } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  pluginFoldersClient,
  type InstalledPlugin,
  type PluginRemoval,
} from "@/lib/api/plugin-folders";

export function PluginRemovalDialog({
  plugin,
  initial,
  returnFocus,
  onClose,
  onRemoved,
  onChanged,
}: {
  plugin: InstalledPlugin;
  initial: PluginRemoval;
  returnFocus: RefObject<HTMLElement | null>;
  onClose: () => void;
  onRemoved: () => void;
  onChanged: () => void;
}) {
  const [preview, setPreview] = useState<PluginRemoval | null>(initial);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState(true);
  const [removed, setRemoved] = useState(false);

  async function submit() {
    setBusy(true);
    setFailure(null);
    try {
      if (preview) {
        await pluginFoldersClient.remove(preview);
        setRemoved(true);
        setOpen(false);
      } else {
        setPreview(
          await pluginFoldersClient.previewRemoval(plugin.folder.name),
        );
      }
    } catch (reason) {
      setPreview(null);
      setFailure(
        describeFailure(
          reason,
          preview ? "remove the plugin" : "review the removal",
        ),
      );
      onChanged();
    } finally {
      setBusy(false);
    }
  }

  const ticketSource = plugin.folder.servers.some((entry) => entry.tickets);
  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => {
        if (!next && !busy) setOpen(false);
      }}
      onExitComplete={() => {
        onClose();
        if (removed) onRemoved();
      }}
      returnFocus={returnFocus}
      initialFocus="cancel"
      size="sm"
      title={`Remove ${plugin.folder.display_name}?`}
      description={
        ticketSource
          ? "Its connector and ticket source go with it. Its folder stays where it is."
          : "Its connectors go with it. Its folder stays where it is."
      }
      blockedReason={null}
      busy={busy}
      primaryLabel={preview ? "Remove plugin" : "Review again"}
      primaryVariant={preview ? "destructive" : "default"}
      onSubmit={() => void submit()}
      error={failure && <FailureAlert size="compact" failure={failure} />}
    >
      <SettingsList>
        <SettingsRow
          title="Its sign-ins, your choices and its own data are deleted"
          description="From this computer. Your account with the service stays."
        />
        {preview && (preview.tickets > 0 || ticketSource) && (
          <SettingsRow
            title={
              preview.tickets === 1
                ? "1 ticket stays"
                : `${preview.tickets} tickets stay`
            }
            description={
              preview.tickets > 0
                ? "Imported tickets stop refreshing."
                : undefined
            }
          />
        )}
        {preview && preview.agents.length > 0 && (
          <SettingsRow
            title={
              preview.agents.length === 1
                ? "1 Automation agent uses it"
                : `${preview.agents.length} Automation agents use it`
            }
            description={
              <>
                <ul className="m-0 list-none p-0">
                  {preview.agents.map((agent) => (
                    <li key={agent.id}>{agent.name}</li>
                  ))}
                </ul>
                <span>A step that needs it fails.</span>
              </>
            }
          />
        )}
      </SettingsList>
    </DialogShell>
  );
}
