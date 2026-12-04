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
  ArrowLeft,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  CloudDownload,
  Download,
  Ellipsis,
  Link,
  Maximize2,
  Minimize2,
  PanelsTopLeft,
  PanelLeft,
  PanelRight,
  Pencil,
  RefreshCw,
  RotateCcw,
  X,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { CopyButton } from "@/components/ui/copy-button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import { Reference } from "@/components/ui/reference";
import { Tooltip } from "@/components/ui/tooltip";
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
      <Download />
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
        {home.kind === "ticket" && <StatusIcon status={home.status} />}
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
 * The header row: the file's glyph and name, then Open (the one primary),
 * Export, Copy link, Details, file actions and Close. Rename edits the name in place.
 */
export function PreviewHeader({
  preview,
  title,
  onClose,
  close,
  onReplace,
  onChanged,
  menuItems,
  renaming,
  onRenamingChange,
  pane = false,
  details,
  compact = false,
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
  /** The heading element: the dialog's title, or the pane's h2. */
  title: (name: ReactNode, visuallyHidden?: boolean) => ReactElement;
  onClose: () => void;
  /** The close button: DialogClose in the viewer, a plain button in a pane. */
  close: (button: ReactNode) => ReactNode;
  onReplace: (() => void) | undefined;
  onChanged: (() => void) | undefined;
  menuItems: ReactNode;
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
  const exportBlocked = storedBlocked(preview);
  const canRestore = Boolean(file?.quarantined) && !preview.gone;
  const notDownloaded = preview.stored?.state === "not_downloaded";
  const exportInMenu = compact && !external;
  const replace = preview.missing && !pane ? undefined : onReplace;
  const hasMoreActions =
    exportInMenu ||
    Boolean(replace) ||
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
            : rename
          : null,
    }),
    [canOpen, file, busy, renaming, hasMoreActions, rename],
  );
  useEffect(() => {
    onCommandsChange?.(callbacks);
    return () => onCommandsChange?.(null);
  }, [callbacks, onCommandsChange]);
  const restoreSize = !compact && viewerSize?.expanded;
  const sizeLabel = restoreSize ? "Restore size" : "Full-window";
  const sizeButton = viewerSize && (
    <IconButton
      label={sizeLabel}
      size="icon-compact"
      disabled={compact}
      onClick={viewerSize.toggle}
    >
      {restoreSize ? <Minimize2 /> : <Maximize2 />}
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
            <PanelLeft />
          </IconButton>
        ) : pane && !paneWidth ? (
          <IconButton
            label="Back to Files"
            size="icon-compact"
            shortcut={shortcutLabel("attachments-back")}
            aria-keyshortcuts={ariaKeyShortcuts("attachments-back")}
            onClick={onClose}
          >
            <ArrowLeft />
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
            {home && (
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
                  <Maximize2 />
                </IconButton>
              </span>
            )}
            {position && (
              <BrowseControls position={position} vertical={expanded} />
            )}
            {openButton &&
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
            {link && (
              <CopyButton
                key={link}
                text={link}
                label="Copy link"
                icon={<Link />}
                size="icon-compact"
              />
            )}
            {file && (
              <IconButton
                label="Details"
                size="icon-compact"
                shortcut={shortcutLabel("attachments-details")}
                aria-keyshortcuts={ariaKeyShortcuts("attachments-details")}
                aria-pressed={details.shown}
                onClick={details.toggle}
              >
                <PanelRight />
              </IconButton>
            )}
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
                  <PanelsTopLeft aria-hidden="true" data-icon="inline-start" />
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
                    size="icon-compact"
                    shortcut={shortcutLabel("attachments-more")}
                    aria-keyshortcuts={ariaKeyShortcuts("attachments-more")}
                    disabled={busy}
                  >
                    <Ellipsis />
                  </IconButton>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  {exportInMenu && (
                    <DropdownMenuItem
                      disabled={busy || exportBlocked !== null}
                      reason={exportBlocked}
                      onSelect={() => exportFile(preview, file)}
                    >
                      <Download aria-hidden="true" />
                      Export file
                    </DropdownMenuItem>
                  )}
                  <DropdownMenuItem onSelect={rename}>
                    <Pencil aria-hidden="true" />
                    Rename…
                  </DropdownMenuItem>
                  {/* While the file is missing the stage offers Replace itself. */}
                  {replace && (
                    <DropdownMenuItem onSelect={replace}>
                      <RefreshCw aria-hidden="true" />
                      Replace…
                    </DropdownMenuItem>
                  )}
                  {pane && notDownloaded && (
                    <DropdownMenuItem
                      onSelect={() =>
                        preview.downloadManually("download the file")
                      }
                    >
                      <CloudDownload aria-hidden="true" />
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
                      <RotateCcw aria-hidden="true" />
                      Restore
                    </DropdownMenuItem>
                  )}
                  {menuItems && (
                    <>
                      <DropdownMenuSeparator />
                      {menuItems}
                    </>
                  )}
                </DropdownMenuContent>
              </DropdownMenu>
            )}
            {file && !hasMoreActions && (
              <IconButton
                ref={actionsTrigger}
                label="Rename…"
                size="icon-compact"
                shortcut={shortcutLabel("attachments-more")}
                aria-keyshortcuts={ariaKeyShortcuts("attachments-more")}
                disabled={busy}
                onClick={rename}
              >
                <Pencil aria-hidden="true" />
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
                  <X />
                </IconButton>,
              )}
          </span>
        )
      }
    />
  );
}
