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
import { CommandBlock } from "@/components/ui/command-block";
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
import { droppedPlugin } from "./plugin-drop";
import { PluginFolderReview } from "./PluginFolderContents";
import "./plugins.css";

/** Reading a plugin saves nothing, whatever stopped it. */
function describeReadFailure(reason: unknown): FailureDescription {
  const failure = describeFailure(reason, "read the plugin");
  switch (failure.code) {
    case "plugin_already_added":
      return { ...failure, title: "This plugin is already added" };
    case "rejected":
      return {
        ...failure,
        sentence: "Nothing was added. Open Details to see why.",
      };
    default:
      return failure;
  }
}

type Choice = "bundle" | "folder";
type Request = { folder: string } | { choice: Choice };

export function PluginFolderDrop({
  enabled,
  busy = false,
  opener,
  folderOpener,
  bundleOnly = false,
  onChoose,
  onDrop,
}: {
  enabled: boolean;
  busy?: boolean;
  opener?: RefObject<HTMLButtonElement | null>;
  folderOpener?: RefObject<HTMLButtonElement | null>;
  bundleOnly?: boolean;
  onChoose: (choice: Choice, button: HTMLButtonElement) => void;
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
      <DesktopIcon name="FolderOpen" size={20} />
      <div className="min-w-0">
        <p className="font-medium">
          {bundleOnly
            ? "Drop the new bundle here"
            : "Drop a plugin’s folder or bundle here"}
        </p>
        <p className="text-muted-foreground">
          {bundleOnly
            ? "You see what changes before it’s installed."
            : "You see what it does before it’s added."}
        </p>
      </div>
      <div className="plugin-folder-drop-actions">
        <Button
          ref={opener}
          type="button"
          variant="outline"
          size="sm"
          disabled={busy}
          onClick={(event) => onChoose("bundle", event.currentTarget)}
        >
          Choose bundle…
        </Button>
        {!bundleOnly && (
          <Button
            ref={folderOpener}
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={(event) => onChoose("folder", event.currentTarget)}
          >
            Choose folder…
          </Button>
        )}
      </div>
    </div>
  );
}

export function PluginFolderDialog({
  request,
  external = false,
  replacing,
  returnFocus,
  onClose,
  onAdded,
}: {
  request?: Request | undefined;
  external?: boolean;
  replacing?: InstalledPlugin | undefined;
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
  const folderChooser = useRef<HTMLButtonElement>(null);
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
    if (!open || !button?.isConnected) return;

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

  async function run(
    describe: (reason: unknown) => FailureDescription,
    perform: () => Promise<void>,
  ) {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    setFailure(null);
    try {
      await perform();
    } catch (reason) {
      if (mounted.current) setFailure(describe(reason));
    } finally {
      busyRef.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  async function prepare(next: Request) {
    await run(describeReadFailure, async () => {
      const button =
        "choice" in next && next.choice === "folder" && !preview
          ? folderChooser.current
          : chooser.current;
      const path =
        "folder" in next
          ? next.folder
          : await pluginFoldersClient.choose(next.choice);
      if (!mounted.current) return;
      if (!path) {
        if ("choice" in next) canceledChooser.current = button;
        return;
      }
      const previous = staged.current;
      if (previous) {
        await pluginFoldersClient.cancel(previous.id);
        staged.current = null;
      }
      if (!mounted.current) return;
      setPreview(null);
      const prepared = await pluginFoldersClient.prepare(path);
      if (!mounted.current) {
        await pluginFoldersClient.cancel(prepared.id);
        return;
      }
      if (
        replacing &&
        (!prepared.bundle ||
          !prepared.update ||
          prepared.folder.name !== replacing.folder.name)
      ) {
        await pluginFoldersClient.cancel(prepared.id);
        setFailure({
          ...describeFailure("", "update the plugin"),
          title: `Choose a bundle for ${replacing.folder.display_name}`,
          sentence: "The selected plugin doesn’t match the installed one.",
        });
        return;
      }
      staged.current = prepared;
      setPreview(prepared);
      setReviewAgain(false);
    });
  }

  async function close() {
    await run(
      (reason) => describeFailure(reason, "cancel the plugin review"),
      async () => {
        if (staged.current) await pluginFoldersClient.cancel(staged.current.id);
        staged.current = null;
        if (mounted.current) setOpen(false);
      },
    );
  }

  async function approve() {
    const action = preview?.update ? "update the plugin" : "add the plugin";
    await run(
      (reason) => describeFailure(reason, action),
      async () => {
        const pending = staged.current;
        if (!pending) return;
        staged.current = null;
        try {
          approved.current = await pluginFoldersClient.approve(pending);
        } catch (reason) {
          if (mounted.current) setReviewAgain(true);
          throw reason;
        }
        if (mounted.current) setOpen(false);
      },
    );
  }

  const chooseAnother = () =>
    void prepare({ choice: preview?.bundle ? "bundle" : "folder" });
  const update = preview?.update && {
    ...preview.update,
    previous: preview.update.previous ?? replacing?.folder,
    installed: replacing?.folder,
    changedAt: replacing?.changed_at,
  };
  const requested = external ? "This request came from outside ticketd. " : "";
  const kind = preview?.bundle ? "bundle" : "folder";
  const trust = `ticketd can’t check who made a plugin. ${update ? "Approve" : "Add"} it only if you trust the ${kind}.`;
  const outcome = !update
    ? "Nothing starts before you connect it."
    : replacing?.changes_pending
      ? "It stays stopped until you do."
      : "Nothing changes until you do.";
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
      size="sm"
      title={
        folder
          ? update
            ? `Approve the changes to ${update.previous?.display_name ?? folder.display_name}?`
            : `Add ${folder.display_name}?`
          : replacing
            ? `Update ${replacing.folder.display_name}`
            : "Add a plugin"
      }
      description={
        folder
          ? `${requested}${trust} ${outcome}`
          : replacing
            ? "Choose the new bundle to review what changed."
            : "A folder or bundle that can bring connectors and a ticket source."
      }
      primaryLabel={
        folder
          ? reviewAgain
            ? "Review again"
            : update
              ? "Approve changes"
              : "Add plugin"
          : null
      }
      primaryIcon={
        folder &&
        !reviewAgain && (
          <DesktopIcon name={update ? "Check" : "Plug"} size={14} />
        )
      }
      blockedReason={null}
      footerLeading={
        folder && (
          <Button
            ref={chooser}
            data-folder-review-choice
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
        if (reviewAgain && preview) {
          if (preview.bundle) chooseAnother();
          else void prepare({ folder: preview.origin });
        } else void approve();
      }}
      error={failure && <FailureAlert size="compact" failure={failure} />}
      busy={busy}
    >
      {preview ? (
        <PluginFolderReview
          folder={preview.folder}
          logos={preview.logos}
          origin={preview.origin}
          bundle={preview.bundle}
          changes={update}
        />
      ) : (
        <>
          <PluginFolderDrop
            enabled={open}
            busy={busy}
            opener={chooser}
            folderOpener={folderChooser}
            bundleOnly={Boolean(replacing)}
            onChoose={(choice) => void prepare({ choice })}
            onDrop={(paths) => {
              const path = droppedPlugin(paths);
              if (typeof path === "string") void prepare({ folder: path });
              else setFailure(path);
            }}
          />
          {!replacing && (
            <div className="plugin-folder-command">
              <p>Or run this in a terminal. It opens the same dialog here:</p>
              <CommandBlock
                command="ticketd plugin add PATH"
                copyLabel="Copy the add command"
              />
            </div>
          )}
        </>
      )}
    </DialogShell>
  );
}
