import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactElement,
  type ReactNode,
  type Ref,
} from "react";
import {
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  CircleAlert,
  Maximize2,
  Minimize2,
} from "@/lib/icons";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { CopyButton } from "@/components/ui/copy-button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import { Reference } from "@/components/ui/reference";
import { Tooltip } from "@/components/ui/tooltip";
import { useCopy } from "@/components/ui/use-copy";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import {
  attachments,
  type Attachment,
  type AttachmentHome,
} from "@/lib/api/attachments";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { FileIcon } from "./AttachmentThumbnail";
import { ExportMarkdownButton } from "./ExportMarkdown";
import { FittedTitle } from "./FittedTitle";
import { RenameAttachment } from "./RenameAttachment";
import { fileType } from "./file-words";
import {
  copyableLink,
  exportFile,
  openBlocked,
  storedBlocked,
} from "./preview-actions";
import type { Preview } from "./use-attachment-preview";

export type AttachmentPreviewCommands = {
  open: (() => void) | null;
  more: (() => void) | null;
};

/** Keeps the reason reachable when a disabled button cannot take focus or pointer events. */
function BlockedControl({
  label,
  reason,
  children,
}: {
  label: string;
  reason: string;
  children: ReactElement;
}) {
  const reasonId = useId();
  return (
    <Tooltip content={reason}>
      <span
        role="group"
        aria-label={label}
        aria-disabled="true"
        aria-describedby={reasonId}
        tabIndex={0}
        className="inline-flex"
      >
        {children}
        <span id={reasonId} hidden>
          {reason}
        </span>
      </span>
    </Tooltip>
  );
}

/** Export, the tray icon (the one Drive references use too); while the bytes are not here it keeps its place and says why. */
function exportButton(
  file: Attachment,
  busy: boolean,
  blocked: string | null,
  preview: Preview,
) {
  const label = "Export file";
  const button = (
    <IconButton
      label={label}
      size="icon-compact"
      disabled={busy || blocked !== null}
      onClick={() => exportFile(preview, file)}
    >
      <DesktopIcon name="Download" />
    </IconButton>
  );
  return blocked ? (
    <BlockedControl label={label} reason={blocked}>
      {button}
    </BlockedControl>
  ) : (
    button
  );
}

/** Where the viewer stands among the files of the place it was opened from. */
export type Position = {
  /** 1-based. */
  index: number;
  total: number;
  step: (delta: -1 | 1) => void;
};

/**
 * "2 of 6", then Previous and Next. At an end the button that would go
 * further stays in place, disabled, and says why; the keys do nothing there.
 */
function BrowseControls({
  position,
  vertical,
}: {
  position: Position;
  vertical: boolean;
}) {
  const { index, total, step } = position;
  const button = (delta: -1 | 1) => {
    const previous = delta < 0;
    const label = previous ? "Previous file" : "Next file";
    const key = previous ? "attachments-previous" : "attachments-next";
    const edge = previous ? index <= 1 : index >= total;
    const Chevron = vertical
      ? previous
        ? ChevronUp
        : ChevronDown
      : previous
        ? ChevronLeft
        : ChevronRight;
    const control = (
      <IconButton
        label={label}
        size="icon-compact"
        shortcut={shortcutLabel(key)}
        aria-keyshortcuts={ariaKeyShortcuts(key)}
        disabled={edge}
        onClick={() => step(delta)}
      >
        <Chevron aria-hidden="true" />
      </IconButton>
    );
    return edge ? (
      <BlockedControl
        label={label}
        reason={previous ? "First file" : "Last file"}
      >
        {control}
      </BlockedControl>
    ) : (
      control
    );
  };
  return (
    <span
      className="attachment-preview-browse"
      role="group"
      aria-label="Browse files"
    >
      <span className="attachment-preview-position">
        {index} of {total}
      </span>
      {button(-1)}
      {button(1)}
    </span>
  );
}

function HomeCrumb({
  home,
  onOpenHome,
  buttonRef,
}: {
  home: AttachmentHome;
  onOpenHome: ((home: AttachmentHome) => void) | undefined;
  buttonRef: Ref<HTMLButtonElement> | undefined;
}) {
  const name = home.kind === "ticket" ? home.reference : home.title;
  const label =
    home.kind === "ticket" ? (
      <Reference>{name}</Reference>
    ) : (
      <span className="truncate">{name}</span>
    );
  return (
    <>
      <span className="attachment-preview-home">
        {home.kind === "ticket" && (
          <StatusIcon status={home.status} own={home.project_status} />
        )}
        <Tooltip
          content={home.title}
          overflowOnly={!onOpenHome && home.kind === "document"}
        >
          {onOpenHome ? (
            <Button
              ref={buttonRef}
              variant="ghost"
              size="inline"
              className="min-w-0 max-w-full"
              onClick={() => onOpenHome(home)}
            >
              {label}
            </Button>
          ) : (
            label
          )}
        </Tooltip>
      </span>
      <span aria-hidden="true" className="attachment-preview-slash">
        /
      </span>
    </>
  );
}

export type PaneWidth = {
  expanded: boolean;
  toggle: () => boolean;
};

/**
 * The file name and actions. A managed viewer puts History first and keeps
 * secondary actions in More. The Files pane has its own direct actions.
 */
export function PreviewHeader({
  preview,
  title,
  onClose,
  close,
  onReplace,
  onReplaceContent,
  onKeepContent,
  onMergeContent,
  history,
  historical = false,
  onChanged,
  menuItems,
  tools,
  renaming,
  onRenamingChange,
  pane = false,
  details,
  compact = false,
  narrowViewer = false,
  position,
  onCommandsChange,
  onOpenHome,
  homeCrumbRef,
  onOpenPlan,
  initialHome,
  paneWidth,
  onOpenViewer,
  viewerSize,
}: {
  preview: Preview;
  /** The place in a set, in the viewer or at full width. */
  position?: Position | undefined;
  paneWidth?: PaneWidth | undefined;
  onOpenViewer?: ((opener: HTMLButtonElement) => void) | undefined;
  viewerSize?: { expanded: boolean; toggle: () => void };
  initialHome?: AttachmentHome | null | undefined;
  onOpenPlan?: ((id: string) => void) | undefined;
  /** Whether the Details panel is open, and the switch. */
  details: { shown: boolean; toggle: () => void };
  /** A compact window: Export moves under "…". */
  compact?: boolean;
  /** The narrow managed viewer moves file navigation into More. */
  narrowViewer?: boolean;
  /** The heading element: the dialog's title, or the pane's h2. */
  title: (name: ReactNode, visuallyHidden?: boolean) => ReactElement;
  onClose: () => void;
  /** The close button: DialogClose in the viewer, a plain button in a pane. */
  close: (button: ReactNode) => ReactNode;
  onReplace: (() => void) | undefined;
  onReplaceContent?: (() => void) | undefined;
  onKeepContent?: ((anchor: HTMLButtonElement) => void) | undefined;
  onMergeContent?: (() => void) | undefined;
  history?: { shown: boolean; toggle: () => void } | undefined;
  historical?: boolean;
  onChanged: (() => void) | undefined;
  menuItems: ReactNode;
  /** More controls for the File, such as its comments. */
  tools?: ReactNode;
  pane?: boolean;
  onOpenHome?: ((home: AttachmentHome) => void) | undefined;
  homeCrumbRef?: Ref<HTMLButtonElement>;
  onCommandsChange?:
    ((commands: AttachmentPreviewCommands | null) => void) | undefined;
  renaming: boolean;
  onRenamingChange: (renaming: boolean) => void;
}) {
  const { file, info, busy, external, uploadedCopy, workspace } = preview;
  const home = info ? info.home : initialHome;
  const expanded = paneWidth?.expanded ?? false;
  const plan = expanded ? home?.plan : null;
  const widthToggle = useRef<HTMLButtonElement>(null);
  const focusWidthToggle = useRef(false);
  const toggleWidth = () => {
    focusWidthToggle.current = true;
    if (!paneWidth?.toggle()) focusWidthToggle.current = false;
  };
  useLayoutEffect(() => {
    if (!focusWidthToggle.current) return;
    focusWidthToggle.current = false;
    widthToggle.current?.focus({ preventScroll: true });
  }, [expanded]);
  const family = fileType(
    file?.original_filename ?? "",
    info?.media_type,
  ).family;
  const blocked = openBlocked(preview);
  const link = copyableLink(preview);
  const { copied, error: copyError, copy } = useCopy();
  const [copyTarget, setCopyTarget] = useState<string>();
  const copyFeedback =
    link === copyTarget ? (copied ? "Copied link" : copyError) : "";
  const MoreIcon = copyFeedback ? (copied ? Check : CircleAlert) : null;
  const exportBlocked = storedBlocked(preview);
  const canRestore = Boolean(file?.quarantined) && !preview.gone;
  const notDownloaded = preview.stored?.state === "not_downloaded";
  const managedViewer = !pane && history !== undefined;
  const openInMenu = managedViewer && compact;
  const exportInMenu = compact && !external;
  const replace = preview.missing && !pane ? undefined : onReplace;
  const hasMoreActions =
    managedViewer ||
    exportInMenu ||
    Boolean(replace) ||
    Boolean(onReplaceContent) ||
    Boolean(onKeepContent) ||
    Boolean(onMergeContent) ||
    (pane && (notDownloaded || canRestore)) ||
    Boolean(menuItems);
  const [moreOpen, setMoreOpen] = useState(false);
  const actionsTrigger = useRef<HTMLButtonElement>(null);
  const wasRenaming = useRef(renaming);
  useLayoutEffect(() => {
    if (
      wasRenaming.current &&
      !renaming &&
      document.activeElement === document.body
    )
      actionsTrigger.current?.focus({ preventScroll: true });
    wasRenaming.current = renaming;
  }, [renaming]);
  const open = useCallback(() => {
    if (file && !busy && blocked === null)
      void preview.action("open the file", () => attachments.open(file.id));
  }, [file, busy, blocked, preview]);
  const openRef = useRef(open);
  useEffect(() => {
    openRef.current = open;
  }, [open]);
  const rename = useCallback(() => onRenamingChange(true), [onRenamingChange]);
  const canOpen = Boolean(file) && !busy && blocked === null;
  const callbacks = useMemo<AttachmentPreviewCommands>(
    () => ({
      open: canOpen ? () => openRef.current() : null,
      more:
        file && !busy && !renaming
          ? hasMoreActions
            ? () => setMoreOpen(true)
            : historical || info?.merged_into
              ? null
              : rename
          : null,
    }),
    [
      canOpen,
      file,
      busy,
      renaming,
      hasMoreActions,
      historical,
      info?.merged_into,
      rename,
    ],
  );
  useEffect(() => {
    onCommandsChange?.(callbacks);
    return () => onCommandsChange?.(null);
  }, [callbacks, onCommandsChange]);
  const restoreSize = !compact && viewerSize?.expanded;
  const sizeLabel = restoreSize ? "Restore size" : "Full-window";
  const SizeIcon = restoreSize ? Minimize2 : Maximize2;
  const sizeButton = !managedViewer && viewerSize && (
    <IconButton
      label={sizeLabel}
      size="icon-compact"
      disabled={compact}
      onClick={viewerSize.toggle}
    >
      <SizeIcon />
    </IconButton>
  );
  const historyButton = history && (
    <IconButton
      label="History"
      size="icon-compact"
      aria-pressed={history.shown}
      onClick={history.toggle}
    >
      <DesktopIcon name="History" />
    </IconButton>
  );
  const openLabel = external ? "Open in Drive" : "Open file";
  const openButton = file && (
    <Button
      variant="outline"
      size="compact"
      aria-keyshortcuts={ariaKeyShortcuts("attachments-open")}
      disabled={busy || blocked !== null}
      // The visible "Open" names what it opens for assistive technology.
      aria-label={openLabel}
      onClick={open}
    >
      {external ? "Open in Drive" : "Open"}
    </Button>
  );
  return (
    <PaneHeader
      title={file?.display_name ?? "Attachment"}
      titleLevel={2}
      leading={
        expanded ? (
          <IconButton
            ref={widthToggle}
            label="Show the Files list"
            size="icon-compact"
            onClick={toggleWidth}
          >
            <DesktopIcon name="PanelLeft" />
          </IconButton>
        ) : pane && !paneWidth ? (
          <IconButton
            label="Back to Files"
            size="icon-compact"
            shortcut={shortcutLabel("attachments-back")}
            aria-keyshortcuts={ariaKeyShortcuts("attachments-back")}
            onClick={onClose}
          >
            <DesktopIcon name="ArrowLeft" />
          </IconButton>
        ) : undefined
      }
      titleEditor={
        renaming && file ? (
          <>
            {title(file.display_name, true)}
            <RenameAttachment
              key={file.id}
              file={file}
              onClose={() => onRenamingChange(false)}
              onRenamed={(next) => {
                preview.renamed(next);
                onChanged?.();
              }}
            />
          </>
        ) : (
          <span className="attachment-preview-crumb">
            {plan && (
              <>
                <span className="attachment-preview-plan">
                  <Tooltip content={plan.name} overflowOnly>
                    {onOpenPlan ? (
                      <Button
                        variant="ghost"
                        size="inline"
                        className="min-w-0 max-w-full"
                        onClick={() => onOpenPlan(plan.id)}
                      >
                        <span className="truncate">{plan.name}</span>
                      </Button>
                    ) : (
                      <span className="truncate">{plan.name}</span>
                    )}
                  </Tooltip>
                </span>
                <span aria-hidden="true" className="attachment-preview-slash">
                  /
                </span>
              </>
            )}
            {home && !narrowViewer && (
              <HomeCrumb
                home={home}
                onOpenHome={onOpenHome}
                buttonRef={homeCrumbRef}
              />
            )}
            <span aria-hidden="true" className="ui-pane-header-icon">
              <FileIcon family={family} />
            </span>
            <FittedTitle
              name={file?.display_name ?? "Attachment"}
              heading={title}
            />
          </span>
        )
      }
      actions={
        !renaming && (
          <span className="attachment-preview-actions">
            {paneWidth && !expanded && (
              <span className="attachment-preview-browse">
                <IconButton
                  ref={widthToggle}
                  label="View full width"
                  size="icon-compact"
                  onClick={toggleWidth}
                >
                  <DesktopIcon name="Maximize2" />
                </IconButton>
              </span>
            )}
            {position && !narrowViewer && (
              <BrowseControls position={position} vertical={expanded} />
            )}
            {tools}
            {managedViewer && historyButton}
            {!openInMenu &&
              openButton &&
              (blocked ? (
                <BlockedControl label={openLabel} reason={blocked}>
                  {openButton}
                </BlockedControl>
              ) : (
                <Tooltip
                  content={openLabel}
                  shortcut={shortcutLabel("attachments-open")}
                >
                  {openButton}
                </Tooltip>
              ))}
            {file && external && workspace && (
              <ExportMarkdownButton
                compact
                size="icon-compact"
                label={uploadedCopy ? "Export" : "Export link"}
                source={{
                  kind: "markdown",
                  body: `<ticketd://attachment/${workspace}/${file.id}>`,
                }}
              />
            )}
            {file &&
              !external &&
              !compact &&
              exportButton(file, busy, exportBlocked, preview)}
            {!managedViewer && link && (
              <CopyButton
                key={link}
                text={link}
                label="Copy link"
                icon={<DesktopIcon name="Link" />}
                size="icon-compact"
              />
            )}
            {!managedViewer && file && (
              <IconButton
                label="Details"
                size="icon-compact"
                shortcut={shortcutLabel("attachments-details")}
                aria-keyshortcuts={ariaKeyShortcuts("attachments-details")}
                aria-pressed={details.shown}
                onClick={details.toggle}
              >
                <DesktopIcon name="PanelRight" />
              </IconButton>
            )}
            {!managedViewer && historyButton}
            {file && onOpenViewer && (
              <Tooltip content="Open viewer">
                <Button
                  variant="ghost"
                  size="compact"
                  data-open-viewer=""
                  aria-label="Open viewer"
                  aria-haspopup="dialog"
                  onClick={(event) => onOpenViewer(event.currentTarget)}
                >
                  <DesktopIcon name="PanelsTopLeft" data-icon="inline-start" />
                  <span>Open viewer</span>
                </Button>
              </Tooltip>
            )}
            {file && hasMoreActions && (
              <DropdownMenu open={moreOpen} onOpenChange={setMoreOpen}>
                <DropdownMenuTrigger asChild>
                  <IconButton
                    ref={actionsTrigger}
                    label="More actions"
                    tooltipLabel={copyFeedback || "More actions"}
                    size="icon-compact"
                    shortcut={shortcutLabel("attachments-more")}
                    aria-keyshortcuts={ariaKeyShortcuts("attachments-more")}
                    disabled={busy}
                  >
                    {MoreIcon ? <MoreIcon /> : <DesktopIcon name="Ellipsis" />}
                  </IconButton>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  {narrowViewer && position && (
                    <>
                      <DropdownMenuItem
                        disabled={position.index <= 1}
                        aria-keyshortcuts={ariaKeyShortcuts(
                          "attachments-previous",
                        )}
                        onSelect={() => position.step(-1)}
                      >
                        <DesktopIcon name="ChevronLeft" />
                        Previous file
                      </DropdownMenuItem>
                      <DropdownMenuItem
                        disabled={position.index >= position.total}
                        aria-keyshortcuts={ariaKeyShortcuts("attachments-next")}
                        onSelect={() => position.step(1)}
                      >
                        <DesktopIcon name="ChevronRight" />
                        Next file
                      </DropdownMenuItem>
                    </>
                  )}
                  {narrowViewer && home && onOpenHome && (
                    <DropdownMenuItem onSelect={() => onOpenHome(home)}>
                      <DesktopIcon name="PanelLeft" />
                      Browse files in{" "}
                      {home.kind === "ticket" ? home.reference : home.title}
                    </DropdownMenuItem>
                  )}
                  {openInMenu && (
                    <DropdownMenuItem
                      disabled={!canOpen}
                      reason={blocked}
                      aria-keyshortcuts={ariaKeyShortcuts("attachments-open")}
                      onSelect={open}
                    >
                      <DesktopIcon name="ExternalLink" />
                      Open file
                      <DropdownMenuShortcut aria-hidden="true">
                        {shortcutLabel("attachments-open")}
                      </DropdownMenuShortcut>
                    </DropdownMenuItem>
                  )}
                  {exportInMenu && (
                    <DropdownMenuItem
                      disabled={busy || exportBlocked !== null}
                      reason={exportBlocked}
                      onSelect={() => exportFile(preview, file)}
                    >
                      <DesktopIcon name="Download" />
                      Export file
                    </DropdownMenuItem>
                  )}
                  {managedViewer && (
                    <DropdownMenuItem
                      aria-keyshortcuts={ariaKeyShortcuts(
                        "attachments-details",
                      )}
                      onSelect={details.toggle}
                    >
                      <DesktopIcon name="PanelRight" />
                      {details.shown ? "Hide details" : "Show details"}
                      <DropdownMenuShortcut aria-hidden="true">
                        {shortcutLabel("attachments-details")}
                      </DropdownMenuShortcut>
                    </DropdownMenuItem>
                  )}
                  {managedViewer && link && (
                    <DropdownMenuItem
                      onSelect={() =>
                        void copy("link", link).then(() => setCopyTarget(link))
                      }
                    >
                      <DesktopIcon name="Link" />
                      Copy link
                    </DropdownMenuItem>
                  )}
                  {!historical && !info?.merged_into && (
                    <DropdownMenuItem onSelect={rename}>
                      <DesktopIcon name="Pencil" />
                      Rename…
                    </DropdownMenuItem>
                  )}
                  {onReplaceContent && (
                    <DropdownMenuItem onSelect={onReplaceContent}>
                      <DesktopIcon name="RefreshCw" />
                      Replace…
                    </DropdownMenuItem>
                  )}
                  {onKeepContent && (
                    <DropdownMenuItem
                      onSelect={() => {
                        if (actionsTrigger.current)
                          onKeepContent(actionsTrigger.current);
                      }}
                    >
                      <DesktopIcon name="Bookmark" />
                      Keep this version…
                    </DropdownMenuItem>
                  )}
                  {onMergeContent && (
                    <DropdownMenuItem onSelect={onMergeContent}>
                      <DesktopIcon name="GitMerge" />
                      Merge into another file…
                    </DropdownMenuItem>
                  )}
                  {/* While the file is missing the stage offers Replace itself. */}
                  {replace && (
                    <DropdownMenuItem onSelect={replace}>
                      <DesktopIcon name="RefreshCw" />
                      {onReplaceContent ? "Replace linked file…" : "Replace…"}
                    </DropdownMenuItem>
                  )}
                  {pane && notDownloaded && (
                    <DropdownMenuItem
                      onSelect={() =>
                        preview.downloadManually("download the file")
                      }
                    >
                      <DesktopIcon name="CloudDownload" />
                      Download
                    </DropdownMenuItem>
                  )}
                  {pane && canRestore && (
                    <DropdownMenuItem
                      onSelect={() =>
                        void preview.action("restore the file", async () => {
                          await attachments.restore(
                            file.id,
                            crypto.randomUUID(),
                          );
                          preview.retryIfShown(file.id);
                          onChanged?.();
                        })
                      }
                    >
                      <DesktopIcon name="RotateCcw" />
                      Restore
                    </DropdownMenuItem>
                  )}
                  {menuItems && (
                    <>
                      <DropdownMenuSeparator />
                      {menuItems}
                    </>
                  )}
                  {managedViewer && viewerSize && !compact && (
                    <>
                      <DropdownMenuSeparator />
                      <DropdownMenuItem onSelect={viewerSize.toggle}>
                        <SizeIcon aria-hidden="true" />
                        {sizeLabel}
                      </DropdownMenuItem>
                    </>
                  )}
                </DropdownMenuContent>
                {managedViewer && (
                  <span className="sr-only" role="status">
                    {copyFeedback}
                  </span>
                )}
              </DropdownMenu>
            )}
            {file && !hasMoreActions && !historical && !info?.merged_into && (
              <IconButton
                ref={actionsTrigger}
                label="Rename…"
                size="icon-compact"
                shortcut={shortcutLabel("attachments-more")}
                aria-keyshortcuts={ariaKeyShortcuts("attachments-more")}
                disabled={busy}
                onClick={rename}
              >
                <DesktopIcon name="Pencil" />
              </IconButton>
            )}
            {sizeButton &&
              (compact ? (
                <BlockedControl
                  label={sizeLabel}
                  reason="The viewer already fills this window."
                >
                  {sizeButton}
                </BlockedControl>
              ) : (
                sizeButton
              ))}
            {!pane &&
              close(
                <IconButton label="Close" size="icon-compact" onClick={onClose}>
                  <DesktopIcon name="X" />
                </IconButton>,
              )}
          </span>
        )
      }
    />
  );
}
