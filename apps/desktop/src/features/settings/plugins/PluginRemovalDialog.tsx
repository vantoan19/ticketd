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
import { noun, plural } from "@/lib/format";
import { Disclosure } from "./ConnectionDisclosure";
import { serviceName } from "./plugin-folder-words";

export function PluginRemovalDialog({
  plugin,
  connectorName,
  initial,
  returnFocus,
  onClose,
  onRemoved,
  onChanged,
}: {
  plugin: InstalledPlugin;
  /** What its only connector calls itself, once it has connected. */
  connectorName: string | undefined;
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

  const { servers, display_name: name } = plugin.folder;
  const connector = servers.length === 1 ? "connector" : "connectors";
  const removed = servers.some((entry) => entry.tickets)
    ? `Its ${connector} and ticket source go with it.`
    : servers.length === 1
      ? "Its connector goes with it."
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
      title={`Remove ${name}?`}
      description={
        plugin.bundle ? removed : `${removed} Its folder stays where it is.`
      }
      blockedReason={null}
      busy={busy}
      primaryLabel={preview ? "Remove plugin" : "Review again"}
      primaryIcon={preview && <DesktopIcon name="Trash2" size={16} />}
      primaryVariant={preview ? "destructive" : "default"}
      onSubmit={() => void submit()}
      error={failure && <FailureAlert size="compact" failure={failure} />}
    >
      <ul className="plugins-consent plugins-access" role="list">
        <Disclosure
          icon="KeyRound"
          heading={`Its ${servers.length === 1 ? "sign-in" : "sign-ins"}, your choices and its own data are deleted`}
        >
          {`From this computer. Your ${servers.length === 1 ? `${connectorName ?? serviceName(plugin.folder, servers[0]!)} account stays` : "accounts stay"}.`}
        </Disclosure>
        {preview && preview.tickets > 0 && (
          <Disclosure
            icon="TicketCheck"
            heading={`${plural(preview.tickets, "ticket")} ${noun(preview.tickets, "stays", "stay")}`}
          >
            {preview.tickets === 1
              ? "It stops refreshing."
              : "They stop refreshing."}
          </Disclosure>
        )}
        {preview && preview.agents.length > 0 && (
          <Disclosure
            icon="Workflow"
            heading={`${plural(preview.agents.length, "Automation agent")} ${noun(preview.agents.length, "uses", "use")} it: ${new Intl.ListFormat("en").format(preview.agents.map((agent) => agent.name))}`}
          >
            A step that needs it fails.
          </Disclosure>
        )}
      </ul>
    </DialogShell>
  );
}
