import { useSaveAsArtifact } from "@/features/artifacts/save-as-artifact";
import { useId, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Badge } from "@/components/ui/badge";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Item } from "@/components/ui/item";
import { Progress } from "@/components/ui/progress";
import { StatusDot } from "@/components/ui/status-dot";
import { StatusLabel } from "@/components/ui/status-label";
import { Tooltip } from "@/components/ui/tooltip";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import type { ThumbnailAvailability } from "@/features/sync-review/availability";
import { LibraryRowTags } from "@/features/tags/LibraryRowTags";
import { handleLibraryRowTagNavigation } from "@/features/tags/library-tags";
import type { TicketTagDisplay } from "@/features/tickets/ticket-tag-display";
import type { GroupedListItemProps } from "@/components/ui/use-grouped-list";
import type {
  AttachmentBrowseRow,
  AttachmentSearchResult,
} from "@/lib/api/attachments";
import { formatDateTime, listTime } from "@/lib/format";
import type { Availability } from "@/lib/sync-review-api";
import {
  AttachmentActionRows,
  type AttachmentActions,
} from "./AttachmentActionRows";
import { libraryFileActions } from "./library-file-actions";
import { AttachmentThumbnailFrame } from "./AttachmentThumbnail";
import { FittedFilename } from "./FittedFilename";
import { useRowMissing } from "./attachment-missing";
import { useNearStill } from "./attachment-still";
import {
  fileCaption,
  fileHomeLabel,
  fileType,
  stateWord,
  usageWord,
} from "./file-words";

export function FileUnreadDot() {
  return (
    <span className="inline-flex">
      <StatusDot tone="unread" size={6} />
      <span className="sr-only">Not opened yet</span>
    </span>
  );
}

export function AttachmentRow({
  row,
  homeInSet,
  availability,
  availabilityKnown,
  thumbnailStorage,
  open,
  crowded = false,
  roving,
  onOpen,
  onRename,
  onDownload,
  onRestore,
  onCopyLink,
  onExport,
  onRemoveRemote,
  onPurge,
  query = "",
  tags,
  sectionTag,
  occurrenceId,
}: {
  row: AttachmentSearchResult | AttachmentBrowseRow;
  homeInSet: boolean;
  availability: Availability | undefined;
  /** Until the desktop's copies are known, a file in the sync storage is not called missing. */
  availabilityKnown: boolean;
  thumbnailStorage: ThumbnailAvailability;
  open: boolean;
  /** Hundreds of files: every row keeps to one line, the open one too. */
  crowded?: boolean;
  roving: GroupedListItemProps;
  onOpen: () => void;
  onRename: () => void;
  onDownload: () => void;
  onRestore: () => void;
  onCopyLink: () => void;
  onExport: () => void;
  onRemoveRemote: () => void;
  onPurge: () => void;
  query?: string;
  tags: readonly TicketTagDisplay[];
  sectionTag?: string;
  occurrenceId?: string;
}) {
  const file = row.attachment;
  const primary = useRef<HTMLButtonElement>(null);
  const [actionsOpen, setActionsOpen] = useState(false);
  const context =
    "usage" in row
      ? usageWord(row.usage)
      : (fileHomeLabel(row.home) ??
        (row.legacy_drafts_pending && !row.used_in
          ? "Kept for recovery"
          : null));
  const downloading = availability?.state === "downloading";
  const notDownloaded = availability?.state === "not_downloaded";
  const { near, ...thumbnail } = useNearStill(
    file,
    "picture-or-pdf",
    thumbnailStorage,
  );
  const missing = useRowMissing(
    file,
    near && availabilityKnown && !notDownloaded && !downloading,
  );
  const state = stateWord(file, missing);
  const storage =
    file.kind === "external_reference"
      ? file.uploaded_copy
        ? "Uploaded copy"
        : "Google Drive"
      : null;
  const failed = notDownloaded && Boolean(availability?.failure);
  // The state of this computer's copy comes first, so it is never the part cut off.
  const copy = downloading
    ? availability.progress === null
      ? "Downloading"
      : `Downloading ${availability.progress}%`
    : failed
      ? "Download failed"
      : notDownloaded && file.kind !== "external_reference"
        ? "Not downloaded"
        : null;
  const pages =
    ("pdf_pages" in row ? row.pdf_pages : null) ??
    (thumbnail.still?.kind === "pdf" ? thumbnail.still.pages : null);
  const addedAt = file.added_at;
  const time = addedAt ? listTime(addedAt) : null;
  const family =
    "family" in row ? row.family : fileType(file.original_filename).family;
  const facts = [fileCaption(file, pages), storage].filter(Boolean).join(" · ");
  const ticketHome = "home" in row && row.home?.kind === "ticket";
  const captionId = useId();
  const unread = !row.opened;
  /**
   * Open and Rename… hand focus to the preview. The ⋯ menu releases its focus
   * trap first; the right-click menu hands focus back to the row on a timer
   * once it unmounts, so the preview opens after that and keeps focus.
   */
  const fromMenu = (run: () => void) => () => {
    if (actionsOpen) {
      flushSync(() => setActionsOpen(false));
      run();
    } else setTimeout(run, 0);
  };
  const saveAsArtifact = useSaveAsArtifact()(file);
  const rows: AttachmentActions = {
    saveAsArtifact,
    onOpen: fromMenu(onOpen),
    rename: fromMenu(onRename),
    ...libraryFileActions(file, false, {
      state: availability?.state,
      download: onDownload,
      restore: onRestore,
      copyLink: onCopyLink,
      exportFile: onExport,
      remove: onRemoveRemote,
      purge: onPurge,
    }),
  };
  return (
    <ContextMenuTarget
      label={`Actions for ${file.display_name}`}
      selected={open}
      menu={() => <AttachmentActionRows actions={rows} />}
    >
      <Item asChild variant="navigator">
        <li
          className="attachment-mrow"
          data-open={open || undefined}
          data-library-tag-row
          onKeyDown={handleLibraryRowTagNavigation}
        >
          <button
            ref={primary}
            type="button"
            data-slot="attachment-row"
            data-library-row-start
            data-id={occurrenceId ?? file.id}
            data-attachment-id={file.id}
            className="attachment-mrow-main"
            aria-label={file.display_name}
            aria-describedby={captionId}
            aria-current={open || undefined}
            {...roving}
            onClick={onOpen}
            aria-keyshortcuts={
              roving["aria-keyshortcuts"] +
              " ArrowRight Enter Shift+F10 ContextMenu"
            }
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                onOpen();
              } else roving.onKeyDown(event);
            }}
          >
            <AttachmentThumbnailFrame
              family={family}
              size="navigator"
              {...thumbnail}
            />
            <span className="attachment-mrow-text">
              <FittedFilename
                single
                wrap={open && !crowded}
                className="attachment-mrow-name"
                name={file.display_name}
                query={query}
              />
              <span className="attachment-mrow-caption" id={captionId}>
                {state === "Missing" ? (
                  <StatusLabel tone="attention" size="caption">
                    Missing
                  </StatusLabel>
                ) : (
                  state && <Badge size="sm">{state}</Badge>
                )}
                {downloading && (
                  <Progress
                    aria-label={`Downloading ${file.display_name}`}
                    value={availability.progress ?? 0}
                  />
                )}
                {unread && <FileUnreadDot />}
                {time && (
                  <span className="sr-only">
                    {`${time}${facts || context ? " ·" : ""}`}
                  </span>
                )}
                {time && (facts || context) ? " " : null}
                {facts && (
                  <span className="attachment-mrow-facts">
                    {copy && (
                      <>
                        <span
                          className="attachment-mrow-copy"
                          data-tone={failed ? "bad" : undefined}
                        >
                          {copy}
                        </span>
                        {" · "}
                      </>
                    )}
                    {facts}
                  </span>
                )}
                {context && facts ? " " : null}
                {context && (
                  <span
                    className={homeInSet ? "sr-only" : "attachment-mrow-home"}
                    data-reference={ticketHome || undefined}
                  >
                    {facts && "· "}
                    {context}
                  </span>
                )}
              </span>
            </span>
          </button>
          {addedAt && time && (
            <Tooltip content={formatDateTime(addedAt)}>
              <time
                className="attachment-mrow-time"
                data-library-row-time
                dateTime={addedAt}
                tabIndex={-1}
              >
                {time}
              </time>
            </Tooltip>
          )}
          {tags.some((tag) => tag.name !== sectionTag) && (
            <span className="attachment-mrow-tag-lane">
              <LibraryRowTags tags={tags} {...(sectionTag && { sectionTag })} />
            </span>
          )}
          {failed && (
            <button
              type="button"
              className="attachment-mrow-retry"
              aria-label={`Retry ${file.display_name}`}
              tabIndex={-1}
              onClick={onDownload}
            >
              Retry
            </button>
          )}
          <span className="attachment-mrow-actions">
            <DropdownMenu open={actionsOpen} onOpenChange={setActionsOpen}>
              <DropdownMenuTrigger asChild>
                <IconButton
                  label={`More actions for ${file.display_name}`}
                  tooltipSide="top"
                  variant="secondary"
                  size="icon-row-action"
                  tabIndex={-1}
                >
                  <DesktopIcon name="Ellipsis" />
                </IconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent
                align="end"
                onCloseAutoFocus={(event) => {
                  if (preserveNewerFocus(event)) return;
                  event.preventDefault();
                  primary.current?.focus();
                }}
              >
                <AttachmentActionRows actions={rows} />
              </DropdownMenuContent>
            </DropdownMenu>
          </span>
        </li>
      </Item>
    </ContextMenuTarget>
  );
}
