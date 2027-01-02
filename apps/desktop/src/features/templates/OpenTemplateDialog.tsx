import { useContext, useRef, useState } from "react";
import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { useNativeFileDrop } from "@/features/attachments/use-native-file-drop";
import { updateClient } from "@/features/updates/client";
import "@/features/attachments/attachment-picker.css";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { yoursClient, type OpenedFile } from "./yours-api";
import "./yours.css";

type Refusal = Exclude<OpenedFile, { kind: "read" }> & { name: string };

/** Reads a template file. Nothing is added by opening one. */
export function OpenTemplateDialog({
  onClose,
  onRead,
}: {
  onClose: () => void;
  onRead: (name: string, file: string) => void;
}) {
  const target = useRef<HTMLDivElement>(null);
  const [over, setOver] = useState(false);
  const [busy, setBusy] = useState(false);
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const settings = useContext(SettingsNavigation);

  async function read(path: string) {
    const name = path.split(/[\\/]/).pop() ?? path;
    setBusy(true);
    setRefusal(null);
    setFailure(null);
    try {
      const opened = await yoursClient.read(path);
      if (opened.kind === "read") onRead(name, opened.file);
      else setRefusal({ ...opened, name });
    } catch (reason) {
      setFailure(describeFailure(reason, `open ${name}`));
    } finally {
      setBusy(false);
    }
  }

  async function choose() {
    try {
      const path = await yoursClient.choose();
      if (path) await read(path);
    } catch (reason) {
      setFailure(describeFailure(reason, "open the file dialog"));
    }
  }

  async function checkForUpdates() {
    try {
      await updateClient.check();
      settings?.("about");
    } catch (reason) {
      setFailure(describeFailure(reason, "check for updates"));
    }
  }

  const dropFailure = useNativeFileDrop(
    target,
    !busy,
    (paths) => {
      if (paths[0]) void read(paths[0]);
    },
    setOver,
  );

  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title="Open a template"
      description="You see what is in the file before anything is added."
      primaryLabel={null}
      cancelLabel="Close"
      blockedReason={null}
      onSubmit={onClose}
      error={failure && <FailureAlert failure={failure} />}
    >
      <div
        ref={target}
        className="attachment-dropzone tpl-drop"
        data-over={over || undefined}
      >
        <DesktopIcon name="FolderOpen" size={20} />
        <p className="font-medium">Drop a template’s file here</p>
        <p className="text-muted-foreground">Its name ends in .ticketd.json</p>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={busy}
          onClick={() => void choose()}
        >
          Choose a file…
        </Button>
      </div>
      {dropFailure && <p className="tpl-save-note">{dropFailure}</p>}
      {refusal?.kind === "newer" && (
        <Alert tone="attention">
          <AlertTitle>{refusal.name} needs a newer ticketd</AlertTitle>
          <AlertDescription>{refusal.message}</AlertDescription>
          <AlertActions>
            <Button
              type="button"
              variant="outline"
              size="compact"
              onClick={() => void checkForUpdates()}
            >
              Check for updates
            </Button>
          </AlertActions>
        </Alert>
      )}
      {refusal?.kind === "refused" && (
        <FailureAlert
          failure={{
            code: "failed",
            title: `Couldn’t open ${refusal.name}`,
            sentence: `${refusal.message} Nothing was added.`,
            action: null,
            details: refusal.details ?? "",
          }}
        />
      )}
    </DialogShell>
  );
}
