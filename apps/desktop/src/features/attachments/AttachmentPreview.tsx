import {
  useCallback,
  useContext,
  useEffect,
  useEffectEvent,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type ComponentProps,
  type CSSProperties,
  type ReactNode,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { open } from "@tauri-apps/plugin-dialog";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  useStatusLine,
  useStatusLineInset,
  type StatusLineMessage,
} from "@/components/ui/use-status-line";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
  PopoverDescription,
  PopoverHeader,
  PopoverTitle,
} from "@/components/ui/popover";
import { ShellSlotProvider } from "@/components/ui/list-header";
import { useDialogPresence } from "@/components/ui/use-dialog-presence";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  attachments,
  type Attachment,
  type AttachmentHome,
  type AttachmentRevision,
  type PreviewInfo,
} from "@/lib/api/attachments";
import { setPreference, usePreferences } from "@/lib/preferences";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { ariaKeyShortcuts, matchesShortcut } from "@/lib/shortcuts";
import { useFileDiscussions } from "@/features/discussions/use-file-discussions";
import { previewPlaces, showsPicture } from "./preview-places";
import { AttachmentContactSheet } from "./AttachmentContactSheet";
import { AttachmentHistory, HistoryTabs } from "./AttachmentHistory";
import {
  CompareFileVersions,
  FileCompareButton,
  type FileVersionPair,
} from "./CompareFileVersions";
import { AttachmentPicker } from "./AttachmentPicker";
import { MergeAttachmentDialog } from "./MergeAttachmentDialog";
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
import { ViewBar, ViewBarGroup } from "./ViewBar";
import { stepZoom } from "./pdf-layout";
import { fileType } from "./file-words";
import { fitScale, type Size } from "./image-layout";
import { useAttachmentContactSheet } from "./file-reads";
import { storedBlocked } from "./preview-actions";
import {
  usePreview,
  useReadAhead,
  type Preview,
  type PreviewTarget,
} from "./use-attachment-preview";
import { useHistoricalPreview } from "./use-historical-preview";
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
const NARROW_VIEWER = "(max-width: 520px)";

function useCompact(query = COMPACT): boolean {
  return useSyncExternalStore(
    (notify) => {
      if (typeof window.matchMedia !== "function") return () => {};
      const media = window.matchMedia(query);
      media.addEventListener("change", notify);
      return () => media.removeEventListener("change", notify);
    },
    () =>
      typeof window.matchMedia === "function" &&
      window.matchMedia(query).matches,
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

/** Below this a Files preview has no room for Details beside the file. */
const DETAILS_ROOM = 696;

/**
 * Details beside a file in the Files pane. A narrow pane folds it away; asking
 * for it there lays it over the file.
 */
function usePaneDetails(pane: RefObject<HTMLElement | null>) {
  const details = usePreviewDetails();
  const [narrow, setNarrow] = useState(false);
  const [asked, setAsked] = useState(false);
  useLayoutEffect(() => {
    const element = pane.current;
    if (!element) return;
    // A pane that is not laid out yet has no width to judge.
    const measure = () =>
      setNarrow(element.clientWidth > 0 && element.clientWidth < DETAILS_ROOM);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [pane]);
  const shown = details.shown && (!narrow || asked);
  return {
    narrow,
    shown,
    toggle: () => {
      if (narrow) setAsked(true);
      // Already the preference: only the narrow pane was holding it back.
      if (shown || !details.shown) details.toggle();
    },
  };
}

function PreviewBody({
  sidePanel,
  alternateStage,
  versionBanner,
  onNavigate,
  notice,
  strip,
  ...stage
}: ComponentProps<typeof PreviewStage> & {
  sidePanel: ReactNode;
  alternateStage?: ReactNode;
  versionBanner?: ReactNode;
  onNavigate?: () => void;
  notice?: ReactNode;
  strip?: ReactNode;
}) {
  return (
    <div className="attachment-preview-body">
      <div className="attachment-preview-main">
        {versionBanner}
        {notice && <div className="attachment-preview-failure">{notice}</div>}
        <PreviewFailure preview={stage.preview} />
        {alternateStage ?? <PreviewStage {...stage} onNavigate={onNavigate} />}
        {strip}
      </div>
      {sidePanel}
    </div>
  );
}

function ViewerStatus({ result }: { result: StatusLineMessage | null }) {
  const statusLine = useStatusLine();
  useStatusLineInset(result ? 48 : 0);
  useEffect(() => {
    if (result) return statusLine.show(result);
  }, [result, statusLine]);
  return null;
}

function KeepVersionPopover({
  anchor,
  onClose,
  onKeep,
}: {
  anchor: HTMLButtonElement;
  onClose: () => void;
  onKeep: (label: string) => void;
}) {
  const anchorRef = useRef(anchor);
  const title = useId();
  const field = useId();
  const [label, setLabel] = useState("");
  return (
    <Popover open onOpenChange={(open) => !open && onClose()}>
      <PopoverAnchor virtualRef={anchorRef} />
      <PopoverContent
        aria-labelledby={title}
        align="end"
        onCloseAutoFocus={(event) => {
          if (!anchor.isConnected) return;
          event.preventDefault();
          anchor.focus();
        }}
      >
        <form
          className="grid gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            if (label.trim()) onKeep(label);
          }}
        >
          <PopoverHeader>
            <PopoverTitle id={title}>Keep this version</PopoverTitle>
            <PopoverDescription>
              Kept versions never expire and get their own link.
            </PopoverDescription>
          </PopoverHeader>
          <label className="grid gap-1 text-sm" htmlFor={field}>
            Name
            <Input
              id={field}
              value={label}
              onChange={(event) => setLabel(event.target.value)}
            />
          </label>
          <div className="flex justify-end gap-2">
            <Button
              type="button"
              variant="ghost"
              size="compact"
              onClick={onClose}
            >
              Cancel
            </Button>
            <Button type="submit" size="compact" disabled={!label.trim()}>
              Keep
            </Button>
          </div>
        </form>
      </PopoverContent>
    </Popover>
  );
}

const revisionDate = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
});
const revisionTime = new Intl.DateTimeFormat(undefined, { timeStyle: "short" });

function revisionCaption(revision: AttachmentRevision) {
  if (revision.label) return revision.label;
  if (!revision.saved_at) return "Older revision";
  const saved = new Date(revision.saved_at);
  if (!Number.isFinite(saved.getTime())) return "Older revision";
  const now = new Date();
  const day =
    saved.toDateString() === now.toDateString()
      ? "Today"
      : revisionDate.format(saved);
  return day + " at " + revisionTime.format(saved);
}

function CompareRevisions({
  current,
  earlier,
  label,
  toggle,
  stageRef,
}: {
  current: Preview;
  earlier: Preview;
  label: string;
  toggle: ReactNode;
  stageRef: RefObject<HTMLDivElement | null>;
}) {
  const [zoom, setZoom] = useState<number | "fit">("fit");
  const fitted = zoom === "fit";
  const pair = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState<Size>({ width: 0, height: 0 });
  const [sizes, setSizes] = useState<Record<string, Size>>({});
  const fit = Math.min(
    1,
    ...Object.values(sizes).map((size) => fitScale(size, room)),
  );
  const scale = fitted ? fit : zoom;
  useLayoutEffect(() => {
    const figure = pair.current?.querySelector("figure");
    if (!figure) return;
    const caption = figure.querySelector("figcaption");
    const measure = () => {
      setRoom({
        width: figure.clientWidth,
        height: figure.clientHeight - (caption?.offsetHeight ?? 0) - 6,
      });
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(figure);
    if (caption) observer.observe(caption);
    return () => observer.disconnect();
  }, []);
  const views = [
    {
      side: "earlier",
      file: earlier.file,
      caption: label,
      workspace: earlier.workspace,
    },
    {
      side: "current",
      file: current.file,
      caption: "Current version",
      workspace: current.workspace,
    },
  ];
  return (
    <div
      ref={stageRef}
      className="attachment-comparison"
      data-fit={fitted || undefined}
      role="group"
      aria-label="Image comparison"
      tabIndex={-1}
      onKeyDown={(event) => {
        if (event.ctrlKey || event.metaKey || event.altKey) return;
        if (event.key === "+" || event.key === "=") setZoom(stepZoom(scale, 1));
        else if (event.key === "-") setZoom(stepZoom(scale, -1));
        else if (event.key === "0") setZoom("fit");
        else return;
        event.preventDefault();
      }}
    >
      <div ref={pair} className="attachment-comparison-pair">
        {views.map(({ side, file, caption, workspace }) => {
          if (!file) return null;
          const width = sizes[side]?.width;
          return (
            <figure
              key={side}
              style={
                width
                  ? ({
                      "--comparison-image-width": width * scale + "px",
                    } as CSSProperties)
                  : undefined
              }
            >
              <figcaption>{caption}</figcaption>
              <div className="attachment-comparison-image q-scroll">
                <img
                  src={attachments.mediaUrl(workspace, file.id, file.locator)}
                  alt={file.display_name}
                  onLoad={({
                    currentTarget: { naturalWidth, naturalHeight },
                  }) => {
                    if (naturalWidth && naturalHeight)
                      setSizes((previous) => ({
                        ...previous,
                        [side]: { width: naturalWidth, height: naturalHeight },
                      }));
                  }}
                />
              </div>
            </figure>
          );
        })}
      </div>
      <ViewBar label="View">
        <ViewBarGroup label="Zoom">
          <IconButton
            label="Zoom out"
            size="icon-compact"
            onClick={() => setZoom(stepZoom(scale, -1))}
          >
            <DesktopIcon name="ZoomOut" />
          </IconButton>
          <span className="view-bar-value">{Math.round(scale * 100)}%</span>
          <IconButton
            label="Zoom in"
            size="icon-compact"
            onClick={() => setZoom(stepZoom(scale, 1))}
          >
            <DesktopIcon name="ZoomIn" />
          </IconButton>
          <Button
            variant="ghost"
            size="compact"
            aria-pressed={fitted}
            onClick={() => setZoom("fit")}
          >
            Fit
          </Button>
        </ViewBarGroup>
        {toggle}
      </ViewBar>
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
  start,
}: {
  target: PreviewTarget;
  /** Opens already renaming or choosing a replacement (a card's menu asked for it). */
  start?: "rename" | "replace";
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
  // The opening selection is a snapshot. A replacement keeps its File ID.
  const liveFile =
    "id" in target
      ? browse?.files.find((file) => file.id === target.id)
      : undefined;
  const preview = usePreview(
    liveFile ? { id: liveFile.id, initial: liveFile } : target,
    warm,
  );
  const { file } = preview;
  const presence = useDialogPresence(onClose);
  const [picker, setPicker] = useState<
    "open" | "committing" | "closing" | null
  >(start === "replace" ? "open" : null);
  const [fullWindow, setFullWindow] = useState(false);
  const [renaming, setRenaming] = useState(start === "rename");
  const [commands, setCommands] = useState<AttachmentPreviewCommands | null>(
    null,
  );
  const compact = useCompact();
  const narrow = useCompact(NARROW_VIEWER);
  const details = usePreviewDetails(showDetailsOnOpen);
  const [historyShown, setHistoryShown] = useState(false);
  const [detailsHiddenByHistory, setDetailsHiddenByHistory] = useState<
    ReadonlySet<string>
  >(() => new Set());
  const [viewed, setViewed] = useState<{
    file: string;
    target: string;
    revision: AttachmentRevision | undefined;
  }>();
  const [keepPrompt, setKeepPrompt] = useState<{
    target: string;
    anchor: HTMLButtonElement;
  }>();
  const [compare, setCompare] = useState(false);
  const [fileComparison, setFileComparison] = useState<{
    id: string;
    target: string;
    pair: FileVersionPair;
    anchor: HTMLButtonElement;
  }>();
  const focusComparison = useRef<"stage" | HTMLElement | null>(null);
  const [mergePrompt, setMergePrompt] = useState<string>();
  const [replacement, setReplacement] = useState<{
    fileId: string;
    outcome: StatusLineMessage;
  }>();
  const result =
    replacement?.fileId === file?.id ? (replacement?.outcome ?? null) : null;
  const viewerTarget = "uri" in target ? target.uri : target.id;
  const detailsShown =
    details.shown && !detailsHiddenByHistory.has(viewerTarget);
  const movePanelFocus = useRef(false);
  const focusPanelTab = useCallback((tab: HTMLButtonElement | null) => {
    if (!tab || !movePanelFocus.current) return;
    movePanelFocus.current = false;
    tab.focus({ preventScroll: true });
  }, []);
  const keepAnchor =
    keepPrompt?.target === viewerTarget ? keepPrompt.anchor : undefined;
  function showKeepPrompt(anchor: HTMLButtonElement) {
    setKeepPrompt({ target: viewerTarget, anchor });
  }
  const historical =
    viewed?.file === file?.id && viewed?.target === viewerTarget
      ? viewed.revision
      : preview.pinned;
  const shownPreview = useHistoricalPreview(preview, historical);
  const managed = file?.kind === "local_snapshot" && !file.uploaded_copy;
  const versionsAvailable =
    managed &&
    !file.quarantined &&
    !preview.info?.merged_into &&
    shownPreview.info !== null &&
    !["missing", "incomplete"].includes(shownPreview.info.status) &&
    storedBlocked(shownPreview) === null;
  const canCompare = Boolean(
    historical &&
    preview.info?.status === "available" &&
    preview.info.media_type?.startsWith("image/") &&
    shownPreview.info?.status === "available" &&
    shownPreview.info.media_type?.startsWith("image/"),
  );
  const comparing = canCompare && compare;
  const comparison =
    fileComparison?.target === viewerTarget && fileComparison.id === file?.id
      ? fileComparison
      : undefined;
  const comparedBefore = useHistoricalPreview(preview, comparison?.pair.before);
  const comparedNow = useHistoricalPreview(preview, comparison?.pair.now);
  function closeComparison() {
    focusComparison.current = comparison?.anchor ?? "stage";
    setFileComparison(undefined);
    setCompare(false);
  }
  function compareVersions(pair: FileVersionPair, anchor: HTMLButtonElement) {
    if (comparison) {
      closeComparison();
    } else if (file) {
      setCompare(false);
      focusComparison.current = "stage";
      setFileComparison({ id: file.id, target: viewerTarget, pair, anchor });
    }
  }
  const comments = useFileDiscussions({
    fileId: file && !preview.gone ? file.id : null,
    revisionId: historical?.id,
    shownLocator: shownPreview.info?.attachment.locator ?? null,
    picture: showsPicture(shownPreview),
    places: previewPlaces(shownPreview),
    onLeave: onClose,
    onViewRevision: (revisionId) =>
      void preview.action("open the reviewed version", async () => {
        const revisions = await attachments.history(file!.id);
        const revision = revisions.find((entry) => entry.id === revisionId);
        if (revision) chooseRevision(revision);
      }),
  });
  const pictureCompareBesideHistory = canCompare && !compact;
  const compareButton = managed &&
    (!historyShown ||
      !historical ||
      pictureCompareBesideHistory ||
      comparing) && (
      <Button
        variant="ghost"
        size="compact"
        aria-pressed={comparing}
        disabled={!canCompare}
        onClick={() => {
          if (comparing) closeComparison();
          else {
            focusComparison.current = "stage";
            setCompare(true);
          }
        }}
      >
        <DesktopIcon name="Columns2" size={14} data-icon="inline-start" />{" "}
        Compare
      </Button>
    );
  function chooseRevision(revision: AttachmentRevision) {
    if (!file || revision.expired_at) return;
    if (revision.current) preview.viewCurrent();
    setViewed({
      file: file.id,
      target: viewerTarget,
      revision: revision.current ? undefined : revision,
    });
    setComparisonOff();
  }
  function backToCurrent() {
    if (!file) return;
    preview.viewCurrent();
    setViewed({ file: file.id, target: viewerTarget, revision: undefined });
    setComparisonOff();
  }
  function refreshCurrent(id: string) {
    warm.delete(id);
    setViewed({ file: id, target: viewerTarget, revision: undefined });
    setComparisonOff();
    preview.retryIfShown(id);
  }
  function setComparisonOff() {
    setCompare(false);
    setFileComparison(undefined);
  }
  function undoAction(id: string, token: string | null | undefined) {
    return token
      ? async () => {
          await attachments.undoContent(token);
          refreshCurrent(id);
        }
      : undefined;
  }
  function keepVersion(label: string) {
    if (!file || !shownPreview.info) return;
    const id = file.id;
    const locator = shownPreview.info.attachment.locator;
    setKeepPrompt(undefined);
    void preview.action("keep this version", async () => {
      const version = await attachments.keepVersion(
        id,
        historical?.id,
        label,
        locator,
      );
      preview.retryIfShown(id);
      chooseRevision(version);
      setReplacement({
        fileId: id,
        outcome: {
          message: `Kept “${version.label}”`,
          action: {
            label: "Copy link",
            run: async () => {
              const uri = await attachments.versionUri(id, version.id);
              await navigator.clipboard.writeText(`<${uri}>`);
              setReplacement({
                fileId: id,
                outcome: { message: "Copied link" },
              });
            },
          },
        },
      });
    });
  }
  function restoreVersion() {
    if (!file || !historical || !shownPreview.info) return;
    const id = file.id;
    const locator = shownPreview.info.attachment.locator;
    const description = historical.label
      ? `“${historical.label}”`
      : historical.saved_at
        ? `the ${new Intl.DateTimeFormat(undefined, { timeStyle: "short" }).format(new Date(historical.saved_at))} revision`
        : "the earlier revision";
    void preview.action("restore this version", async () => {
      if (preview.awaited) await preview.availability.download(id);
      const updated = await attachments.restoreVersion(
        id,
        historical.id,
        locator,
      );
      refreshCurrent(id);
      const undo = undoAction(id, updated.undo_token);
      setReplacement({
        fileId: id,
        outcome: { message: `Restored ${description}`, ...(undo && { undo }) },
      });
    });
  }
  function showHistory() {
    setDetailsHiddenByHistory((previous) =>
      new Set(previous).add(viewerTarget),
    );
    setHistoryShown(true);
  }
  function showDetails() {
    setHistoryShown(false);
    setDetailsHiddenByHistory((previous) => {
      if (!previous.has(viewerTarget)) return previous;
      const next = new Set(previous);
      next.delete(viewerTarget);
      return next;
    });
    if (!details.shown) details.toggle();
  }
  function toggleDetails() {
    if (comments.open) {
      comments.hide();
      showDetails();
      return;
    }
    if (historyShown || !detailsShown) showDetails();
    else details.toggle();
  }
  function replaceContents() {
    if (!file) return;
    const { id, display_name: name } = file;
    const report = (outcome: StatusLineMessage) =>
      setReplacement({ fileId: id, outcome });
    async function save(path: string) {
      try {
        const updated = await attachments.updateContent(id, path);
        if (updated.changed) refreshCurrent(id);
        const undo = undoAction(id, updated.undo_token);
        report({
          message: updated.changed
            ? `Replaced ${updated.attachment.display_name}`
            : "Nothing changed. The new file is identical.",
          ...(undo && { undo }),
        });
      } catch (error) {
        const failure = describeFailure(error, `replace ${name}`);
        report({
          message: `Couldn’t replace ${name}`,
          details: failure.details,
          tone: "error",
          action: {
            label: "Retry",
            run: () => preview.action("replace the file", () => save(path)),
          },
        });
      }
    }
    void preview.action("replace the file", async () => {
      const path = await open({ title: "Replace file" });
      if (typeof path === "string") await save(path);
    });
  }
  const stage = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const focus = focusComparison.current;
    focusComparison.current = null;
    if (!focus) return;
    const next =
      focus === "stage" || !focus.isConnected ? stage.current : focus;
    next?.focus({ preventScroll: true });
  }, [comparing, comparison]);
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
  const at = browse?.index ?? ("id" in target ? ids.indexOf(target.id) : -1);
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
    if (file.id !== sheet.anchor) {
      setSavedPdfPosition(null);
      setComparisonOff();
    }
    setFading(true);
    setAnnouncement("");
    returningFromSheet.current = "stage";
    setSheet(null);
  }
  const step = (delta: -1 | 1) => {
    const next = browse?.files[at + delta];
    if (!browse || !walking || !next) return;
    setSavedPdfPosition(null);
    setComparisonOff();
    setFading(true);
    setRenaming(false);
    setAnnouncement(
      `${next.display_name}, ${fileType(next.original_filename).word}, ${at + delta + 1} of ${ids.length}`,
    );
    browse.onSelect(next, at + delta);
  };
  useReadAhead(
    preview.workspace,
    walking ? [ids[at - 1], ids[at + 1]].filter((id) => id !== undefined) : [],
    preview.info !== null,
    warm,
  );
  const shownId = "id" in target ? target.id : viewerTarget;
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
  useEffect(() => {
    if (
      start === "replace" &&
      (!replacementRequest.current ||
        replacementRequest.current.controller.signal.aborted)
    ) {
      replacementRequest.current = {
        controller: new AbortController(),
        committed: false,
      };
    }
    return () => replacementRequest.current?.controller.abort();
  }, [start]);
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
          // Comments handle their own Esc: leaving a region or closing the panel.
          if (
            event.target instanceof HTMLElement &&
            event.target.closest(".file-discussions, .file-regions")
          ) {
            event.preventDefault();
            return;
          }
          if (sheet) {
            event.preventDefault();
            returnToFile();
            return;
          }
          if (
            comparison ||
            (comparing &&
              !(
                event.target instanceof HTMLElement &&
                event.target.closest(".attachment-history")
              ))
          ) {
            event.preventDefault();
            closeComparison();
            return;
          }
          if (historyShown) {
            event.preventDefault();
            setHistoryShown(false);
            stage.current?.focus({ preventScroll: true });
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
            toggleDetails();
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
              data-narrow-toolbar={(managed && narrow) || undefined}
            >
              <PreviewHeader
                onOpenHome={openHome}
                homeCrumbRef={homeCrumb}
                preview={shownPreview}
                title={(name, visuallyHidden) => (
                  <DialogTitle
                    className={visuallyHidden ? "sr-only" : undefined}
                  >
                    {name}
                    {historical && !visuallyHidden && (
                      <span
                        aria-hidden="true"
                        className="attachment-preview-version-title"
                      >
                        {" · " + revisionCaption(historical)}
                      </span>
                    )}
                  </DialogTitle>
                )}
                onClose={close}
                close={(button) => <DialogClose asChild>{button}</DialogClose>}
                onReplace={historical ? undefined : replace}
                historical={Boolean(historical)}
                onReplaceContent={
                  managed &&
                  !historical &&
                  !preview.info?.merged_into &&
                  !preview.gone &&
                  !preview.awaited &&
                  !preview.missing &&
                  !file.quarantined
                    ? replaceContents
                    : undefined
                }
                onMergeContent={
                  versionsAvailable && !historical
                    ? () => setMergePrompt(viewerTarget)
                    : undefined
                }
                onKeepContent={
                  versionsAvailable && !historical ? showKeepPrompt : undefined
                }
                tools={comments.button}
                history={
                  managed
                    ? {
                        shown: historyShown && !comments.open,
                        toggle: () => {
                          if (comments.open) {
                            comments.hide();
                            showHistory();
                          } else if (historyShown) setHistoryShown(false);
                          else showHistory();
                        },
                      }
                    : undefined
                }
                onChanged={undefined}
                menuItems={
                  historical && !shownPreview.missing ? (
                    <DropdownMenuItem onSelect={backToCurrent}>
                      <DesktopIcon name="RotateCcw" />
                      Back to current
                    </DropdownMenuItem>
                  ) : fromOpeningReference && !historical ? (
                    menuItems
                  ) : undefined
                }
                renaming={renaming}
                onRenamingChange={setRenaming}
                details={{
                  shown: !comments.open && !historyShown && detailsShown,
                  toggle: toggleDetails,
                }}
                compact={compact}
                narrowViewer={managed && narrow}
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
                {historical && ". Viewing " + revisionCaption(historical)}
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
                <ViewerStatus result={result} />
                {file && mergePrompt === viewerTarget && (
                  <MergeAttachmentDialog
                    source={file}
                    onClose={() => setMergePrompt(undefined)}
                    onMerged={(merge, destination) => {
                      setMergePrompt(undefined);
                      refreshCurrent(file.id);
                      setReplacement({
                        fileId: file.id,
                        outcome: {
                          message: `Merged 1 file into ${destination.display_name}`,
                          icon: <DesktopIcon name="Check" />,
                          undo: async () => {
                            await attachments.undoMerge(merge);
                            refreshCurrent(file.id);
                          },
                        },
                      });
                    }}
                  />
                )}
                {keepAnchor && (
                  <KeepVersionPopover
                    anchor={keepAnchor}
                    onClose={() => setKeepPrompt(undefined)}
                    onKeep={keepVersion}
                  />
                )}
                <PreviewBody
                  preview={shownPreview}
                  pictureOverlay={comments.overlay}
                  pdfPlacing={comments.pdf}
                  htmlPlacing={comments.html}
                  mediaPlacing={comments.media}
                  sidePanel={
                    comments.panel ||
                    (historyShown && managed ? (
                      <AttachmentHistory
                        key={file.id}
                        id={file.id}
                        attempt={preview.attempt}
                        locator={file.locator}
                        selected={historical?.id}
                        onSelect={chooseRevision}
                        onCompare={
                          pictureCompareBesideHistory
                            ? undefined
                            : compareVersions
                        }
                        comparing={Boolean(comparison)}
                        onDetails={() => {
                          movePanelFocus.current = true;
                          showDetails();
                        }}
                        focusSelected={focusPanelTab}
                        keep={
                          versionsAvailable && !historical?.label
                            ? {
                                onOpen: showKeepPrompt,
                                pending: preview.busy,
                                expanded: !!keepAnchor,
                              }
                            : undefined
                        }
                        restore={
                          versionsAvailable && historical
                            ? {
                                onRestore: restoreVersion,
                                pending: preview.busy,
                              }
                            : undefined
                        }
                      />
                    ) : detailsShown ? (
                      <PreviewDetails
                        preview={preview}
                        onNavigate={close}
                        onClose={toggleDetails}
                        heading={
                          managed ? (
                            <HistoryTabs
                              showingHistory={false}
                              onChange={() => {
                                movePanelFocus.current = true;
                                showHistory();
                              }}
                              focusSelected={focusPanelTab}
                            />
                          ) : undefined
                        }
                      />
                    ) : null)
                  }
                  versionBanner={
                    historical &&
                    shownPreview.missing && (
                      <div className="attachment-version-banner text-sm">
                        <span>Viewing {revisionCaption(historical)}</span>
                        <Button
                          variant="ghost"
                          size="compact"
                          disabled={shownPreview.busy}
                          onClick={() => void shownPreview.downloadVersion?.()}
                        >
                          Download version
                        </Button>
                        <Button
                          variant="ghost"
                          size="compact"
                          onClick={backToCurrent}
                        >
                          Back to current
                        </Button>
                      </div>
                    )
                  }
                  alternateStage={
                    comparison ? (
                      <CompareFileVersions
                        before={comparedBefore}
                        now={comparedNow}
                        pair={comparison.pair}
                        stageRef={stage}
                        onClose={closeComparison}
                        toolbar={
                          <FileCompareButton
                            pressed
                            onClick={closeComparison}
                          />
                        }
                      />
                    ) : comparing ? (
                      <CompareRevisions
                        current={preview}
                        earlier={shownPreview}
                        label={
                          historical
                            ? revisionCaption(historical)
                            : "Older revision"
                        }
                        toggle={compareButton}
                        stageRef={stage}
                      />
                    ) : null
                  }
                  imageControls={compareButton}
                  narrowPicture={managed && narrow}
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
                  onReplace={historical ? undefined : replace}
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
  active = true,
  onClose,
  onChanged,
  menuItems,
  renameRequest = 0,
  onRenameRequestHandled,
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
  /** False while Files is hidden in a kept page; pauses preview side effects without unmounting drafts. */
  active?: boolean;
  onClose: () => void;
  onChanged: () => void;
  /** The file no longer exists: the pane drops out without a word. */
  onMissing?: () => void;
  /** The file was renamed here or elsewhere: its name now is `file.display_name`. */
  onRenamed?: (file: Attachment) => void;
  menuItems?: ReactNode;
  /** Bumped by the list's "Rename…" to start renaming in the header. */
  renameRequest?: number;
  /** Clears a handled rename request so returning to Files never restarts a completed rename. */
  onRenameRequestHandled?: () => void;
  onOpenHome?: (home: AttachmentHome) => void;
  onOpenPlan?: ((id: string) => void) | undefined;
  initialHome?: AttachmentHome | null | undefined;
  onOpenViewer?: (file: Attachment, opener: HTMLButtonElement) => void;
  paneWidth?: PaneWidth | undefined;
  browse?: Browse | undefined;
  notice?: ReactNode;
  onCommandsChange?: (commands: AttachmentPreviewCommands | null) => void;
}) {
  const preview = usePreview({ id: initial.id, initial }, undefined, active);
  useRecordAttachmentOpen(
    preview.workspace,
    initial.id,
    active && preview.info !== null && !preview.gone,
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
  const paneRef = useRef<HTMLElement>(null);
  const details = usePaneDetails(paneRef);
  const compact = useCompact();
  const [renaming, setRenaming] = useState(renameRequest > 0);
  const [mergeSource, setMergeSource] = useState<Attachment>();
  const [seenRename, setSeenRename] = useState({
    id: initial.id,
    request: renameRequest,
  });
  if (seenRename.id !== initial.id) {
    setSeenRename({ id: initial.id, request: renameRequest });
    setRenaming(renameRequest > 0);
  } else if (seenRename.request !== renameRequest) {
    setSeenRename({ id: initial.id, request: renameRequest });
    if (renameRequest > 0) setRenaming(true);
  }
  const handleRenameRequestHandled = useEffectEvent(() =>
    onRenameRequestHandled?.(),
  );
  useEffect(() => {
    if (renameRequest > 0) handleRenameRequestHandled();
  }, [initial.id, renameRequest]);
  if (mergeSource && mergeSource.id !== initial.id) setMergeSource(undefined);
  const { file, info } = preview;
  const canMerge =
    file?.kind === "local_snapshot" &&
    !file.uploaded_copy &&
    !file.quarantined &&
    info !== null &&
    !info.merged_into &&
    !["missing", "incomplete"].includes(info.status) &&
    storedBlocked(preview) === null;
  const statusLine = useStatusLine();
  const openSettings = useContext(SettingsNavigation);
  const titleId = `attachment-preview-${initial.id}`;
  const heading = useRef<HTMLHeadingElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const htmlStageCommands = useRef<HtmlStageCommands>(null);
  const comments = useFileDiscussions({
    fileId: file && !preview.gone ? file.id : null,
    shownLocator: info?.attachment.locator ?? null,
    picture: showsPicture(preview),
    places: previewPlaces(preview),
  });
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
  const focusHeadingIfActive = useEffectEvent(() => {
    if (!active) return;
    const focused = document.activeElement;
    if (
      focused === document.body ||
      (focused instanceof HTMLButtonElement && focused.disabled)
    )
      heading.current?.focus({ preventScroll: true });
  });
  useLayoutEffect(() => {
    focusHeadingIfActive();
  }, [initial.id, paneWidth?.expanded]);
  return (
    <section
      ref={paneRef}
      className="attachment-preview"
      data-overlay-details={!paneWidth || details.narrow || undefined}
      aria-labelledby={titleId}
      onKeyDown={(event) => {
        if (event.defaultPrevented || mergeSource) return;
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
        details={{
          shown: !comments.open && details.shown,
          toggle: () => {
            if (!comments.open) details.toggle();
            else {
              comments.hide();
              if (!details.shown) details.toggle();
            }
          },
        }}
        tools={comments.button}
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
        onMergeContent={canMerge ? () => setMergeSource(file) : undefined}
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
        pictureOverlay={comments.overlay}
        pdfPlacing={comments.pdf}
        htmlPlacing={comments.html}
        mediaPlacing={comments.media}
        sidePanel={
          comments.panel ||
          (details.shown ? (
            <PreviewDetails
              preview={preview}
              onClose={() => {
                // The X goes with the panel: hand focus back so the file's keys keep working.
                const opener = paneRef.current?.querySelector<HTMLElement>(
                  `button[aria-keyshortcuts="${ariaKeyShortcuts("attachments-details")}"]`,
                );
                (opener ?? heading.current)?.focus({ preventScroll: true });
                details.toggle();
              }}
            />
          ) : null)
        }
        renaming={renaming}
        htmlPreviewActive={active}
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
      {mergeSource && (
        <MergeAttachmentDialog
          source={mergeSource}
          onClose={() => setMergeSource(undefined)}
          onMerged={(merge, destination) => {
            const refresh = () => {
              preview.retryIfShown(merge.source_id);
              onChanged();
            };
            setMergeSource((source) =>
              source === mergeSource ? undefined : source,
            );
            refresh();
            statusLine.show({
              message: `Merged 1 file into ${destination.display_name}`,
              icon: <DesktopIcon name="Check" />,
              undo: async () => {
                await attachments.undoMerge(merge);
                refresh();
              },
            });
          }}
        />
      )}
    </section>
  );
}
