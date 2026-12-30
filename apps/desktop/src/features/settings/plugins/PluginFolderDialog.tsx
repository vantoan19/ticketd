import {
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { useNativeFileDrop } from "@/features/attachments/use-native-file-drop";
import "@/features/attachments/attachment-picker.css";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  pluginFoldersClient,
  type InstalledPlugin,
  type PluginFolderPreview,
} from "@/lib/api/plugin-folders";
import { PluginFolderContents } from "./PluginFolderContents";

export function PluginFolderDrop({
  enabled,
  busy = false,
  opener,
  onChoose,
  onDrop,
}: {
  enabled: boolean;
  busy?: boolean;
  opener?: RefObject<HTMLButtonElement | null>;
  onChoose: () => void;
  onDrop: (paths: string[]) => void;
}) {
  const target = useRef<HTMLDivElement>(null);
  const [over, setOver] = useState(false);
  useNativeFileDrop(target, enabled && !busy, onDrop, setOver);
  return (
    <div
      ref={target}
      className="attachment-dropzone plugin-folder-drop"
      data-over={(enabled && !busy && over) || undefined}
    >
      <DesktopIcon name="Folder" />
      <div className="min-w-0">
        <p className="text-sm font-medium">Drop a plugin’s folder here</p>
        <p className="text-xs text-muted-foreground">
          You see what it does before it’s added.
        </p>
      </div>
      <Button
        ref={opener}
        type="button"
        variant="outline"
        size="sm"
        disabled={busy}
        onClick={onChoose}
      >
        Choose folder…
      </Button>
    </div>
  );
}

type Request = { folder: string } | { choice: true };

export function PluginFolderDialog({
  request,
  command = false,
  returnFocus,
  onClose,
  onAdded,
}: {
  request?: Request | undefined;
  command?: boolean;
  returnFocus?: RefObject<HTMLButtonElement | null> | undefined;
  onClose: () => void;
  onAdded: (plugin: InstalledPlugin) => void;
}) {
  const [open, setOpen] = useState(true);
  const [preview, setPreview] = useState<PluginFolderPreview | null>(null);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const [reviewAgain, setReviewAgain] = useState(false);
  const chooser = useRef<HTMLButtonElement>(null);
  const canceledChooser = useRef<HTMLButtonElement | null>(null);
  const busyRef = useRef(false);
  const mounted = useRef(false);
  const staged = useRef<PluginFolderPreview | null>(null);
  const approved = useRef<InstalledPlugin | null>(null);

  const prepareOnOpen = useEffectEvent((next: Request) => void prepare(next));
  useEffect(() => {
    mounted.current = true;
    // Defer the initial action until this mount is retained. A StrictMode
    // setup/cleanup replay must not open a second native picker.
    const timer = request && setTimeout(() => prepareOnOpen(request), 0);
    return () => {
      clearTimeout(timer);
      mounted.current = false;
      const pending = staged.current;
      staged.current = null;
      if (pending)
        void pluginFoldersClient.cancel(pending.id).catch(() => undefined);
    };
  }, [request]);

  useLayoutEffect(() => {
    if (busy) return;
    const button = canceledChooser.current;
    canceledChooser.current = null;
    if (!open || !button?.isConnected || chooser.current !== button) return;

    // Wait until the chooser is enabled. A newer focus target takes precedence.
    const active = document.activeElement;
    if (
      active === document.body ||
      active === document.documentElement ||
      active === button.closest('[role="dialog"]')
    ) {
      button.focus({ preventScroll: true });
    }
  }, [busy, open]);

  async function run(action: string, perform: () => Promise<void>) {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    setFailure(null);
    try {
      await perform();
    } catch (reason) {
      if (mounted.current) setFailure(describeFailure(reason, action));
    } finally {
      busyRef.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  async function prepare(next: Request) {
    await run("read the plugin folder", async () => {
      const button = chooser.current;
      const path =
        "folder" in next ? next.folder : await pluginFoldersClient.choose();
      if (!mounted.current) return;
      if (!path) {
        if ("choice" in next) canceledChooser.current = button;
        return;
      }
      const previous = staged.current;
      if (previous) {
        await pluginFoldersClient.cancel(previous.id);
        staged.current = null;
        if (mounted.current) setPreview(null);
      }
      const prepared = await pluginFoldersClient.prepare(path);
      if (!mounted.current) {
        await pluginFoldersClient.cancel(prepared.id);
        return;
      }
      staged.current = prepared;
      setPreview(prepared);
      setReviewAgain(false);
    });
  }

  async function close() {
    await run("cancel adding the plugin", async () => {
      if (staged.current) await pluginFoldersClient.cancel(staged.current.id);
      staged.current = null;
      if (mounted.current) setOpen(false);
    });
  }

  async function approve() {
    await run("add the plugin", async () => {
      const pending = staged.current;
      if (!pending) return;
      staged.current = null;
      try {
        approved.current = await pluginFoldersClient.approve(pending.id);
      } catch (reason) {
        const installed = await pluginFoldersClient.list().catch(() => []);
        approved.current =
          installed.find(
            (plugin) =>
              plugin.folder.name === pending.folder.name &&
              plugin.origin === pending.origin &&
              plugin.revision === pending.revision,
          ) ?? null;
        if (!approved.current) {
          void pluginFoldersClient.cancel(pending.id).catch(() => undefined);
          if (mounted.current) setReviewAgain(true);
          throw reason;
        }
      }
      if (mounted.current) setOpen(false);
    });
  }

  const chooseAnother = () => void prepare({ choice: true });
  const folder = preview?.folder;
  return (
    <DialogShell
      key={preview?.id ?? "pick"}
      open={open}
      onOpenChange={(next) => {
        if (!next) void close();
      }}
      onExitComplete={() => {
        if (approved.current) onAdded(approved.current);
        onClose();
      }}
      {...(returnFocus && { returnFocus })}
      initialFocus="cancel"
      size="md"
      title={folder ? `Add ${folder.display_name}?` : "Add a plugin"}
      description={
        folder
          ? `${command ? "A command asked to add this plugin. " : ""}ticketd can’t check who made a plugin. Add it only if you trust the folder. Nothing starts before you connect it.`
          : "A plugin is a folder. It can bring connectors and a ticket source."
      }
      primaryLabel={
        folder ? (reviewAgain ? "Review again" : "Add plugin") : null
      }
      blockedReason={null}
      footerLeading={
        folder && (
          <Button
            ref={chooser}
            type="button"
            variant="ghost"
            size="sm"
            disabled={busy}
            onClick={chooseAnother}
          >
            Choose another…
          </Button>
        )
      }
      onSubmit={() => {
        if (reviewAgain && preview) void prepare({ folder: preview.origin });
        else void approve();
      }}
      error={failure && <FailureAlert size="compact" failure={failure} />}
      busy={busy}
    >
      {preview ? (
        <PluginFolderContents
          folder={preview.folder}
          origin={preview.origin}
          review
        />
      ) : (
        <>
          <PluginFolderDrop
            enabled={open}
            busy={busy}
            opener={chooser}
            onChoose={chooseAnother}
            onDrop={(paths) => {
              const path = paths[0];
              if (paths.length === 1 && path) void prepare({ folder: path });
              else
                setFailure({
                  ...describeFailure(null, "read plugin folders"),
                  title: "Choose one plugin folder at a time.",
                  sentence:
                    "Drop one folder here or choose it from this computer.",
                });
            }}
          />
          <p className="text-sm text-muted-foreground">
            Or run <code className="font-mono">ticketd plugin add FOLDER</code>{" "}
            in a terminal. It opens the same dialog here.
          </p>
        </>
      )}
    </DialogShell>
  );
}
