import {
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type ComponentProps,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { FailureAlert } from "@/components/ui/failure-alert";
import { ShellSlotProvider } from "@/components/ui/list-header";
import { useDialogPresence } from "@/components/ui/use-dialog-presence";
import type {
  Attachment,
  AttachmentHome,
  PreviewInfo,
} from "@/lib/api/attachments";
import { setPreference, usePreferences } from "@/lib/preferences";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { ariaKeyShortcuts, matchesShortcut } from "@/lib/shortcuts";
import { AttachmentContactSheet } from "./AttachmentContactSheet";
import { AttachmentPicker } from "./AttachmentPicker";
import { FileSetStrip } from "./FileSetStrip";
import type { HtmlStageCommands } from "./HtmlStage";
import { openHtmlFindShortcut } from "./html-preview-keys";
import type { PdfReadingPosition } from "./PdfStage";
import { PreviewDetails } from "./PreviewDetails";
import { useRecordAttachmentOpen } from "./attachment-opens";
import {
  PreviewHeader,
  type AttachmentPreviewCommands,
  type PaneWidth,
  type Position,
} from "./PreviewHeader";
import { PreviewStage } from "./PreviewStage";
import { fileType } from "./file-words";
import { useAttachmentContactSheet } from "./file-reads";
import {
  usePreview,
  useReadAhead,
  type Preview,
  type PreviewTarget,
} from "./use-attachment-preview";
import "./attachment-preview.css";

export type { AttachmentPreviewCommands } from "./PreviewHeader";
export type { PreviewTarget } from "./use-attachment-preview";

export type ReferenceReplacement = (
  file: Attachment,
  requestId: string,
  signal: AbortSignal,
) => Promise<void>;

/** Under 880px wide the viewer is a sheet 12px from the window's edges. */
const COMPACT = "(max-width: 879px)";
function useCompact(): boolean {
  return useSyncExternalStore(
    (notify) => {
      if (typeof window.matchMedia !== "function") return () => {};
      const media = window.matchMedia(COMPACT);
      media.addEventListener("change", notify);
      return () => media.removeEventListener("change", notify);
    },
    () =>
      typeof window.matchMedia === "function" &&
      window.matchMedia(COMPACT).matches,
    () => false,
  );
}

/** The failure of the last action (open, export, rename, restore), in place. */
function PreviewFailure({ preview }: { preview: Preview }) {
  // While the file waits in Drive, or nothing loaded, the stage shows it.
  if (!preview.error || preview.awaited || !preview.info) return null;
  return (
    <div className="attachment-preview-failure">
      <FailureAlert size="compact" failure={preview.error} />
    </div>
  );
}

function usePreviewDetails(showOnOpen = false) {
  const { attachmentDetails } = usePreferences();
  const [openedWithDetails, setOpenedWithDetails] = useState(showOnOpen);
  const shown = attachmentDetails || openedWithDetails;
  return {
    shown,
    toggle: () => {
      setOpenedWithDetails(false);
      setPreference("attachmentDetails", !shown);
    },
  };
}

function PreviewBody({
  detailsShown,
  onNavigate,
  notice,
  strip,
  ...stage
}: ComponentProps<typeof PreviewStage> & {
  detailsShown: boolean;
  onNavigate?: () => void;
  notice?: ReactNode;
  strip?: ReactNode;
}) {
  return (
    <div className="attachment-preview-body">
      <div className="attachment-preview-main">
        {notice && <div className="attachment-preview-failure">{notice}</div>}
        <PreviewFailure preview={stage.preview} />
        <PreviewStage {...stage} onNavigate={onNavigate} />
        {strip}
      </div>
      {detailsShown && (
        <PreviewDetails preview={stage.preview} onNavigate={onNavigate} />
      )}
    </div>
  );
}

type Origin = {
  /** What had focus when the viewer opened: the card or link that opened it. */
  focus: HTMLElement | null;
  /** Every ancestor of it, and the document, with their positions (the top included). */
  scroll: [Element, number][];
};

/**
 * macOS WebKit does not focus a button or link that is clicked: focus stays on
 * the body, or lands on the nearest focusable container. So the opener of a
 * mouse-opened viewer is what was last pressed, not what has focus.
 */
let pressed: { target: Element; at: number } | null = null;
if (typeof document !== "undefined")
  document.addEventListener(
    "pointerdown",
    (event) => {
      if (event.target instanceof Element)
        pressed = { target: event.target, at: event.timeStamp };
    },
    true,
  );
const OPENER_MS = 5000;

/** What opened the viewer: what has focus, or the control just pressed that took none. */
function captureOpener(): HTMLElement | null {
  const active = document.activeElement;
  const focused =
    active instanceof HTMLElement && active !== document.body ? active : null;
  if (pressed && performance.now() - pressed.at < OPENER_MS) {
    const control = pressed.target.closest<HTMLElement>(
      "button, a[href], [role='button'], [tabindex]",
    );
    if (
      control?.isConnected &&
      (!focused || (focused !== control && focused.contains(control)))
    )
      return control;
  }
  return focused;
}

/** Reads where the reviewer is, so closing the viewer can put them back. */
function captureOrigin(opener?: HTMLElement): Origin {
  const focus = opener ?? captureOpener();
  const scroll: [Element, number][] = [];
  for (let node: Element | null = focus; node; node = node.parentElement)
    scroll.push([node, node.scrollTop]);
  const root = document.scrollingElement;
  if (root) scroll.push([root, root.scrollTop]);
  return { focus, scroll };
}

function restoreScroll(scroll: [Element, number][]) {
  for (const [element, top] of scroll)
    if (element.isConnected && element.scrollTop !== top)
      element.scrollTop = top;
}

/** The files of the place the viewer was opened from, and the way to move among them. */
export type Browse = {
  /** In the order that place shows them. */
  files: Attachment[];
  /** The zero-based occurrence when the same attachment appears more than once. */
  index?: number;
  /** The file that should now be shown; the caller changes the viewer's target. */
  onSelect: (file: Attachment, index: number) => void;
};

/**
 * The viewer uses the shared header, stage and Details for files opened from
 * tickets, Plans, Documents and Chats. Replace… swaps the viewer for the picker.
 */
export function AttachmentPreview({
  target: openingTarget,
  onClose,
  onReplace,
  lockReplacementWhileWriting = false,
  menuItems,
  notice,
  fallbackFocus,
  opener,
  browse: openingBrowse,
  source,
  showDetailsOnOpen,
}: {
  target: PreviewTarget;
  showDetailsOnOpen?: boolean;
  onClose: () => void;
  /**
   * Previous and Next walk these files (J and K); with fewer than two, or when
   * the target is not one of them, there is nothing to walk.
   */
  browse?: Browse;
  /** Optional context for the current file, with an action that closes the viewer. */
  source?: {
    content: ReactNode;
    actionLabel?: string;
    onAction?: () => void;
    /** Quiet words at the end when there is no action. */
    note?: string;
  };
  onReplace?: ReferenceReplacement | undefined;
  /** The owner cannot cancel its association write after it starts. */
  lockReplacementWhileWriting?: boolean;
  /** Actions of the place that opened it, after a separator in "…" (Detach from ticket). */
  menuItems?: ReactNode;
  /** The last failure of one of those actions, shown above the stage. */
  notice?: ReactNode;
  /** The invoking control when the caller can identify it directly. */
  opener?: HTMLElement;
  /** Where focus goes on close when what opened the viewer is gone. */
  fallbackFocus?: () => HTMLElement | null;
}) {
  const [sheet, setSheet] = useState<{
    home: AttachmentHome;
    anchor: string;
  } | null>(null);
  const [homeWalk, setHomeWalk] = useState<{
    files: Attachment[];
    selected: Attachment;
    referenceId: string;
  } | null>(null);
  const target = homeWalk
    ? { id: homeWalk.selected.id, initial: homeWalk.selected }
    : openingTarget;
  const browse: Browse | undefined = homeWalk
    ? {
        files: homeWalk.files,
        onSelect: (file: Attachment) =>
          setHomeWalk({ ...homeWalk, selected: file }),
      }
    : openingBrowse;
  // The home supplies the browse order. Reference actions still belong to the opener.
  const fromOpeningReference =
    homeWalk === null || homeWalk.selected.id === homeWalk.referenceId;
  const [warm] = useState(() => new Map<string, PreviewInfo>());
  const preview = usePreview(target, warm);
  const { file } = preview;
  const presence = useDialogPresence(onClose);
  const [picker, setPicker] = useState<
    "open" | "committing" | "closing" | null
  >(null);
  const [fullWindow, setFullWindow] = useState(false);
  const [renaming, setRenaming] = useState(false);
  const [commands, setCommands] = useState<AttachmentPreviewCommands | null>(
    null,
  );
  const compact = useCompact();
  const details = usePreviewDetails(showDetailsOnOpen);
  const stage = useRef<HTMLDivElement>(null);
  const htmlStageCommands = useRef<HtmlStageCommands>(null);
  const homeCrumb = useRef<HTMLButtonElement>(null);
  const capturePdfPosition = useRef<(() => PdfReadingPosition) | null>(null);
  const [savedPdfPosition, setSavedPdfPosition] = useState<{
    id: string;
    attempt: number;
    position: PdfReadingPosition;
  } | null>(null);
  // What the reviewer was looking at when the viewer opened, to put back on close.
  // It stays the opener while files are stepped through.
  const [origin] = useState(() => captureOrigin(opener));
  const ids = browse?.files.map((entry) => entry.id) ?? [];
  const at = "id" in target ? (browse?.index ?? ids.indexOf(target.id)) : -1;
  const walking = browse !== undefined && ids.length > 1 && at >= 0;
  const [fading, setFading] = useState(false);
  const [announcement, setAnnouncement] = useState("");
  const returningFromSheet = useRef<"crumb" | "stage" | null>(null);
  function openHome(home: AttachmentHome) {
    if (!file) return;
    const position = capturePdfPosition.current?.();
    setSavedPdfPosition(
      position ? { id: file.id, attempt: preview.attempt, position } : null,
    );
    setSheet({ home, anchor: file.id });
  }
  function returnToFile() {
    returningFromSheet.current = "crumb";
    setSheet(null);
  }
  function chooseFromHome(file: Attachment, files: Attachment[]) {
    if (!sheet) return;
    setHomeWalk({
      files,
      selected: file,
      referenceId: homeWalk?.referenceId ?? sheet.anchor,
    });
    if (file.id !== sheet.anchor) setSavedPdfPosition(null);
    setFading(true);
    setAnnouncement("");
    returningFromSheet.current = "stage";
    setSheet(null);
  }
  const step = (delta: -1 | 1) => {
    const next = browse?.files[at + delta];
    if (!browse || !walking || !next) return;
    setSavedPdfPosition(null);
    setFading(true);
    setRenaming(false);
    setAnnouncement(
      `${next.display_name}, ${fileType(next.original_filename).word}, ${at + delta + 1} of ${ids.length}`,
    );
    browse.onSelect(next, at + delta);
  };
  useReadAhead(
    walking ? [ids[at - 1], ids[at + 1]].filter((id) => id !== undefined) : [],
    preview.info !== null,
    warm,
  );
  const shownId = "id" in target ? target.id : "";
  // Stepping opens the next file at its top. After the sheet, focus returns to
  // the crumb that opened it or moves to the stage of the tile that was chosen.
  useLayoutEffect(() => {
    if (sheet) return;
    const fromSheet = returningFromSheet.current;
    returningFromSheet.current = null;
    if (!fading && !fromSheet) return;
    if (fromSheet === "crumb") {
      (homeCrumb.current ?? stage.current)?.focus({ preventScroll: true });
      return;
    }
    if (!fromSheet && stage.current) {
      stage.current.scrollTop = 0;
      stage.current.scrollLeft = 0;
    }
    const active = document.activeElement;
    // Focus on the viewer itself is what a click on Previous or Next leaves in
    // WebKit, which does not focus buttons: the reading keys should still work.
    if (
      fromSheet ||
      active === document.body ||
      active === stage.current?.closest("[role='dialog']") ||
      (active instanceof HTMLButtonElement && active.disabled)
    )
      stage.current?.focus({ preventScroll: true });
  }, [shownId, at, fading, sheet]);
  const replacementRequest = useRef<{
    controller: AbortController;
    committed: boolean;
  } | null>(null);
  const openSettings = useContext(SettingsNavigation);
  useEffect(() => () => replacementRequest.current?.controller.abort(), []);
  function close() {
    replacementRequest.current?.controller.abort();
    presence.close();
  }
  const replace =
    onReplace && fromOpeningReference
      ? () => {
          replacementRequest.current?.controller.abort();
          replacementRequest.current = {
            controller: new AbortController(),
            committed: false,
          };
          setPicker("open");
        }
      : undefined;
  const replacing = picker !== null && onReplace !== undefined && file !== null;
  useRecordAttachmentOpen(
    preview.workspace,
    file?.id ?? shownId,
    presence.dialog.open &&
      sheet === null &&
      !replacing &&
      preview.info !== null &&
      !preview.gone,
  );
  if (replacing)
    return (
      <AttachmentPicker
        open={picker !== "closing"}
        single
        replacing={file.display_name}
        preventDismiss={picker === "committing"}
        onExitComplete={onClose}
        resolveReturnFocus={() =>
          picker === "closing" ? (fallbackFocus?.() ?? origin.focus) : null
        }
        onOpenChange={(open) => {
          if (open || picker === "closing") return;
          if (replacementRequest.current?.committed) {
            // The picker finishes insertion and its upload journal before it closes.
            setPicker("closing");
            return;
          }
          if (picker === "committing") return;
          replacementRequest.current?.controller.abort();
          replacementRequest.current = null;
          setPicker(null);
        }}
        onPick={async (replacement, requestId) => {
          if (replacement.id === file.id)
            throw new Error(
              "That file is already attached here. Choose a different file.",
            );
          const request = replacementRequest.current;
          if (!request)
            throw new Error("Select the reference again before replacing it.");
          const { signal } = request.controller;
          signal.throwIfAborted();
          if (lockReplacementWhileWriting) setPicker("committing");
          try {
            await onReplace(replacement, requestId, signal);
            signal.throwIfAborted();
            request.committed = true;
          } catch (reason) {
            if (lockReplacementWhileWriting) setPicker("open");
            throw reason;
          }
        }}
      />
    );
  const position: Position | undefined = walking
    ? { index: at + 1, total: ids.length, step }
    : undefined;
  return (
    <Dialog
      open={presence.dialog.open}
      onOpenChange={(open) => {
        if (!open) close();
      }}
    >
      <DialogContent
        variant="flush"
        size="viewer"
        data-attachment-viewer=""
        expanded={fullWindow}
        showCloseButton={false}
        inert={!presence.dialog.open || undefined}
        // The opener, unless it is gone (the file was detached meanwhile).
        resolveReturnFocus={() =>
          origin.focus?.isConnected ? origin.focus : (fallbackFocus?.() ?? null)
        }
        onEscapeKeyDown={(event) => {
          if (sheet) {
            event.preventDefault();
            returnToFile();
            return;
          }
          // Renaming is a field too: Esc cancels it first. The dialog hears the key
          // before the form does, so it cancels here and keeps the viewer open.
          if (renaming) {
            event.preventDefault();
            setRenaming(false);
            return;
          }
          if (htmlStageCommands.current?.handleEscape()) {
            event.preventDefault();
            return;
          }
          // In a field of the format (the PDF's page number), Esc leaves the field first.
          const field =
            event.target instanceof HTMLElement &&
            event.target.closest("[data-view-field]");
          if (!field) return;
          event.preventDefault();
          stage.current?.focus({ preventScroll: true });
        }}
        onOpenAutoFocus={(event) => {
          // The stage takes focus, so Space and the reading keys work at once.
          event.preventDefault();
          stage.current?.focus({ preventScroll: true });
        }}
        onCloseAutoFocus={() => {
          // Put the ticket back where it was, whichever file was shown last.
          const restore = () => restoreScroll(origin.scroll);
          restore();
          queueMicrotask(restore);
          if (!presence.dialog.open) presence.dialog.onExitComplete();
        }}
        onKeyDown={(event) => {
          if (sheet || event.defaultPrevented) return;
          if (openHtmlFindShortcut(event, htmlStageCommands.current)) return;
          if (
            event.target instanceof HTMLElement &&
            event.target.closest(
              "input, textarea, select, [contenteditable], [role='menu']",
            )
          )
            return;
          if (file && matchesShortcut(event, "attachments-details")) {
            event.preventDefault();
            details.toggle();
          } else if (matchesShortcut(event, "attachments-open")) {
            event.preventDefault();
            commands?.open?.();
          } else if (matchesShortcut(event, "attachments-more")) {
            event.preventDefault();
            commands?.more?.();
          } else if (walking && matchesShortcut(event, "attachments-next")) {
            // At the last file the key does nothing; it never wraps around.
            event.preventDefault();
            step(1);
          } else if (
            walking &&
            matchesShortcut(event, "attachments-previous")
          ) {
            event.preventDefault();
            step(-1);
          }
        }}
      >
        {/* The viewer is a dialog in a portal: it takes none of the shell's header controls. */}
        <ShellSlotProvider nav={null} crumb={null}>
          {sheet ? (
            <ViewerContactSheet
              home={sheet.home}
              visible={presence.dialog.open}
              onBack={returnToFile}
              onClose={close}
              onSelect={chooseFromHome}
            />
          ) : (
            <div
              className="attachment-preview relative"
              data-overlay-details={compact || undefined}
            >
              <PreviewHeader
                onOpenHome={openHome}
                homeCrumbRef={homeCrumb}
                preview={preview}
                title={(name, visuallyHidden) => (
                  <DialogTitle
                    className={visuallyHidden ? "sr-only" : undefined}
                  >
                    {name}
                  </DialogTitle>
                )}
                onClose={close}
                close={(button) => <DialogClose asChild>{button}</DialogClose>}
                onReplace={replace}
                onChanged={undefined}
                menuItems={fromOpeningReference ? menuItems : undefined}
                renaming={renaming}
                onRenamingChange={setRenaming}
                details={details}
                compact={compact}
                viewerSize={{
                  expanded: fullWindow,
                  toggle: () => setFullWindow((expanded) => !expanded),
                }}
                position={position}
                onCommandsChange={setCommands}
              />
              <DialogDescription className="sr-only">
                {file
                  ? `${fileType(file.original_filename).word} preview`
                  : "Preview"}
              </DialogDescription>
              <div aria-live="polite" className="sr-only">
                {announcement}
              </div>
              {source && fromOpeningReference && (
                <div className="attachment-preview-source text-sm">
                  {source.content}
                  {source.actionLabel && source.onAction ? (
                    <Button
                      variant="ghost"
                      size="compact"
                      className="ms-auto"
                      onClick={() => {
                        source.onAction?.();
                        close();
                      }}
                    >
                      {source.actionLabel}
                    </Button>
                  ) : (
                    source.note && (
                      <span className="ms-auto text-xs text-muted-foreground">
                        {source.note}
                      </span>
                    )
                  )}
                </div>
              )}
              <StatusLineRegion inside>
                <PreviewBody
                  preview={preview}
                  detailsShown={details.shown}
                  renaming={renaming}
                  onNavigate={close}
                  onHtmlEscape={close}
                  htmlStageCommands={htmlStageCommands}
                  notice={fromOpeningReference ? notice : undefined}
                  stageRef={stage}
                  capturePdfPosition={capturePdfPosition}
                  pdfReadingPosition={
                    savedPdfPosition?.id === file?.id &&
                    savedPdfPosition?.attempt === preview.attempt
                      ? savedPdfPosition.position
                      : undefined
                  }
                  place={position && `${position.index} of ${position.total}`}
                  fading={fading}
                  onReplace={replace}
                  onRestoreBackup={
                    openSettings
                      ? () => {
                          close();
                          openSettings("backups-export");
                        }
                      : undefined
                  }
                  onChanged={undefined}
                />
              </StatusLineRegion>
            </div>
          )}
        </ShellSlotProvider>
      </DialogContent>
    </Dialog>
  );
}

function ViewerContactSheet({
  home,
  visible,
  onBack,
  onClose,
  onSelect,
}: {
  home: AttachmentHome;
  visible: boolean;
  onBack: () => void;
  onClose: () => void;
  onSelect: (file: Attachment, files: Attachment[]) => void;
}) {
  const read = useAttachmentContactSheet(visible ? home : null);
  const loadedHome = read.value?.[0]?.home;
  const source =
    loadedHome?.id === home.id && loadedHome.kind === home.kind
      ? loadedHome
      : home;
  function select(file: Attachment) {
    if (read.value)
      onSelect(
        file,
        read.value.map(({ attachment }) => attachment),
      );
  }

  return (
    <>
      <DialogTitle className="sr-only">
        {source.title} contact sheet
      </DialogTitle>
      <DialogDescription className="sr-only">
        Files in home order
      </DialogDescription>
      <AttachmentContactSheet
        source={source}
        rows={read.value}
        failure={read.failure}
        onRetry={read.retry}
        backLabel="Back to file"
        onBack={onBack}
        onClose={onClose}
        onBrowse={select}
        onSelect={select}
      />
    </>
  );
}

/**
 * The library's detail pane: the same header, stage and facts as the viewer,
 * in a pane beside the list. `menuItems` adds the library's own actions
 * (Delete permanently…, Remove from ticketd…) after a separator in "…";
 * `onChanged` refreshes the list after a rename or restore.
 */
export function AttachmentPreviewPane({
  file: initial,
  onClose,
  onChanged,
  menuItems,
  renameRequest = 0,
  onCommandsChange,
  onOpenHome,
  onOpenPlan,
  initialHome,
  onOpenViewer,
  paneWidth,
  browse,
  notice,
  onMissing,
  onRenamed,
}: {
  file: Attachment;
  onClose: () => void;
  onChanged: () => void;
  /** The file no longer exists: the pane drops out without a word. */
  onMissing?: () => void;
  /** The file was renamed here or elsewhere: its name now is `file.display_name`. */
  onRenamed?: (file: Attachment) => void;
  menuItems?: ReactNode;
  /** Bumped by the list's "Rename…" to start renaming in the header. */
  renameRequest?: number;
  onOpenHome?: (home: AttachmentHome) => void;
  onOpenPlan?: ((id: string) => void) | undefined;
  initialHome?: AttachmentHome | null | undefined;
  onOpenViewer?: (file: Attachment, opener: HTMLButtonElement) => void;
  paneWidth?: PaneWidth | undefined;
  browse?: Browse | undefined;
  notice?: ReactNode;
  onCommandsChange?: (commands: AttachmentPreviewCommands | null) => void;
}) {
  const preview = usePreview({ id: initial.id, initial });
  useRecordAttachmentOpen(
    preview.workspace,
    initial.id,
    preview.info !== null && !preview.gone,
  );
  const missingFile =
    preview.info === null && preview.error?.code === "not_found";
  useEffect(() => {
    if (missingFile) onMissing?.();
  }, [missingFile, onMissing]);
  const renamed =
    preview.file?.id === initial.id &&
    preview.file.display_name !== initial.display_name
      ? preview.file
      : null;
  useEffect(() => {
    if (renamed) onRenamed?.(renamed);
  }, [renamed, onRenamed]);
  const details = usePreviewDetails();
  const compact = useCompact();
  const [renaming, setRenaming] = useState(renameRequest > 0);
  const renameTarget = `${initial.id}:${renameRequest}`;
  const [seenRenameTarget, setSeenRenameTarget] = useState(renameTarget);
  if (seenRenameTarget !== renameTarget) {
    setSeenRenameTarget(renameTarget);
    setRenaming(renameRequest > 0);
  }
  const openSettings = useContext(SettingsNavigation);
  const titleId = `attachment-preview-${initial.id}`;
  const heading = useRef<HTMLHeadingElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const htmlStageCommands = useRef<HtmlStageCommands>(null);
  const at = browse?.files.findIndex((file) => file.id === initial.id) ?? -1;
  const position: Position | undefined =
    browse && at >= 0
      ? {
          index: at + 1,
          total: browse.files.length,
          step: (delta) => {
            const next = browse.files[at + delta];
            if (next) browse.onSelect(next, at + delta);
          },
        }
      : undefined;
  useLayoutEffect(() => {
    heading.current?.focus({ preventScroll: true });
  }, []);
  useLayoutEffect(() => {
    if (!stage.current) return;
    stage.current.scrollTop = 0;
    stage.current.scrollLeft = 0;
  }, [initial.id]);
  useLayoutEffect(() => {
    const active = document.activeElement;
    if (
      active === document.body ||
      (active instanceof HTMLButtonElement && active.disabled)
    )
      heading.current?.focus({ preventScroll: true });
  }, [initial.id, paneWidth?.expanded]);
  return (
    <section
      className="attachment-preview"
      data-overlay-details={!paneWidth || undefined}
      aria-labelledby={titleId}
      onKeyDown={(event) => {
        if (event.defaultPrevented) return;
        if (openHtmlFindShortcut(event, htmlStageCommands.current)) return;
        if (
          event.key === "Escape" &&
          htmlStageCommands.current?.handleEscape()
        ) {
          event.preventDefault();
          return;
        }
        if (
          event.target instanceof HTMLElement &&
          event.target.closest(
            "input, textarea, select, [contenteditable], [role='menu']",
          )
        )
          return;
        if (position && matchesShortcut(event, "attachments-next")) {
          event.preventDefault();
          position.step(1);
        } else if (position && matchesShortcut(event, "attachments-previous")) {
          event.preventDefault();
          position.step(-1);
        } else if (matchesShortcut(event, "attachments-details")) {
          event.preventDefault();
          details.toggle();
        } else if (matchesShortcut(event, "attachments-open")) {
          event.preventDefault();
          event.currentTarget
            .querySelector<HTMLButtonElement>(
              "button:is([aria-label='Open file'], [aria-label='Open in Drive'])",
            )
            ?.click();
        }
        if (matchesShortcut(event, "attachments-more")) {
          event.preventDefault();
          const shortcut = ariaKeyShortcuts("attachments-more");
          const action = event.currentTarget.querySelector<HTMLButtonElement>(
            `button[aria-keyshortcuts="${shortcut}"]`,
          );
          if (action?.getAttribute("aria-haspopup") === "menu")
            action.dispatchEvent(
              new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }),
            );
          else action?.click();
        }
      }}
    >
      <PreviewHeader
        pane
        onCommandsChange={onCommandsChange}
        onOpenHome={onOpenHome}
        onOpenPlan={onOpenPlan}
        initialHome={initialHome}
        onOpenViewer={
          onOpenViewer && !preview.gone
            ? (opener) => onOpenViewer(preview.file ?? initial, opener)
            : undefined
        }
        paneWidth={paneWidth}
        position={position}
        preview={preview}
        details={details}
        compact={compact}
        title={(name, visuallyHidden) => (
          <h2
            ref={visuallyHidden ? undefined : heading}
            tabIndex={visuallyHidden ? undefined : -1}
            className={visuallyHidden ? "sr-only" : undefined}
            id={titleId}
          >
            {name}
          </h2>
        )}
        onClose={onClose}
        close={(button) => button}
        onReplace={undefined}
        onChanged={onChanged}
        menuItems={menuItems}
        renaming={renaming}
        onRenamingChange={setRenaming}
      />
      <div aria-live="polite" className="sr-only">
        {position &&
          `${preview.file?.display_name ?? initial.display_name}, ${position.index} of ${position.total}`}
      </div>
      <PreviewBody
        preview={preview}
        detailsShown={details.shown}
        renaming={renaming}
        stageRef={stage}
        notice={notice}
        onHtmlEscape={onClose}
        htmlStageCommands={htmlStageCommands}
        strip={browse && <FileSetStrip {...browse} currentId={initial.id} />}
        onReplace={undefined}
        onRestoreBackup={
          openSettings ? () => openSettings("backups-export") : undefined
        }
        onChanged={onChanged}
      />
    </section>
  );
}
