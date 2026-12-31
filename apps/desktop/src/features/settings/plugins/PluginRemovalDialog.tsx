import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  pluginFoldersClient,
  type InstalledPlugin,
  type PluginRemoval,
} from "@/lib/api/plugin-folders";
import { Disclosure } from "./ConnectionDisclosure";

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
  const cancelReview = useRef<HTMLButtonElement>(null);

  useLayoutEffect(() => {
    if (!preview || preview === initial) return;
    // A fresh preview replaces the retry action while the dialog stays open.
    cancelReview.current?.focus({ preventScroll: true });
  }, [initial, preview]);

  async function submit() {
    setBusy(true);
    setFailure(null);
    try {
      if (preview) {
        await pluginFoldersClient.remove(preview);
        // Apply the saved result before the dialog’s focus cleanup runs.
        onRemoved();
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
  const removed = ticketSource
    ? "Its connector and ticket source go with it."
    : "Its connectors go with it.";
  return (
    <DialogShell
      open={open}
      onOpenChange={(next) => {
        if (!next && !busy) setOpen(false);
      }}
      onExitComplete={onClose}
      returnFocus={returnFocus}
      initialFocus="cancel"
      cancelRef={cancelReview}
      size="sm"
      title={`Remove ${plugin.folder.display_name}?`}
      description={
        plugin.bundle ? removed : `${removed} Its folder stays where it is.`
      }
      blockedReason={null}
      busy={busy}
      primaryLabel={preview ? "Remove plugin" : "Review again"}
      primaryIcon={preview && <DesktopIcon name="Trash2" size={14} />}
      primaryVariant={preview ? "destructive" : "default"}
      onSubmit={() => void submit()}
      error={failure && <FailureAlert size="compact" failure={failure} />}
    >
      <ul className="plugins-consent plugin-removal-consent" role="list">
        <Disclosure
          icon="KeyRound"
          heading="Its sign-ins, your choices and its own data are deleted"
        >
          From this computer. Your account with the service stays.
        </Disclosure>
        {preview && (preview.tickets > 0 || ticketSource) && (
          <Disclosure
            icon="TicketCheck"
            heading={
              preview.tickets === 1
                ? "1 ticket stays"
                : `${preview.tickets} tickets stay`
            }
          >
            {preview.tickets > 0 && "Imported tickets stop refreshing."}
          </Disclosure>
        )}
        {preview && preview.agents.length > 0 && (
          <Disclosure
            icon="Workflow"
            heading={
              preview.agents.length === 1
                ? "1 Automation agent uses it"
                : `${preview.agents.length} Automation agents use it`
            }
          >
            <ul className="m-0 list-none p-0" role="list">
              {preview.agents.map((agent) => (
                <li key={agent.id}>{agent.name}</li>
              ))}
            </ul>
            <span>A step that needs it fails.</span>
          </Disclosure>
        )}
      </ul>
    </DialogShell>
  );
}
