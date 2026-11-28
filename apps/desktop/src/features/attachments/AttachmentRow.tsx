import { useRef, useState, type ReactNode } from "react";
import { flushSync } from "react-dom";
import { Ellipsis } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Item } from "@/components/ui/item";
import { Progress } from "@/components/ui/progress";
import { StatusDot } from "@/components/ui/status-dot";
import { StatusLabel } from "@/components/ui/status-label";
import { Tooltip } from "@/components/ui/tooltip";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import type { GroupedListItemProps } from "@/components/ui/use-grouped-list";
import type {
  AttachmentBrowseRow,
  AttachmentSearchResult,
} from "@/lib/api/attachments";
import { formatDateTime, listTime } from "@/lib/format";
import type { Availability } from "@/lib/sync-review-api";
import { AttachmentThumbnailFrame } from "./AttachmentThumbnail";
import { FittedFilename } from "./FittedFilename";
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
  open,
  roving,
  onOpen,
  onRename,
  menu,
  query = "",
}: {
  row: AttachmentSearchResult | AttachmentBrowseRow;
  homeInSet: boolean;
  availability: Availability | undefined;
  /** Until the desktop's copies are known, a file in the sync storage is not called missing. */
  availabilityKnown: boolean;
  open: boolean;
  roving: GroupedListItemProps;
  onOpen: () => void;
  onRename: () => void;
  menu: ReactNode;
  query?: string;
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
  const missing =
    Boolean(row.missing) && availabilityKnown && !notDownloaded && !downloading;
  const state = stateWord(file, missing);
  const storage =
    file.kind === "external_reference"
      ? file.uploaded_copy
        ? "Uploaded copy"
        : "Google Drive"
      : notDownloaded
        ? "Not downloaded"
        : null;
  const thumbnail = useNearStill(
    file,
    availabilityKnown && !notDownloaded && !downloading,
    "picture-or-pdf",
  );
  const pages =
    ("pdf_pages" in row ? row.pdf_pages : null) ??
    (thumbnail.still?.kind === "pdf" ? thumbnail.still.pages : null);
  const addedAt = file.added_at;
  const time = addedAt ? listTime(addedAt) : null;
  const family =
    "family" in row ? row.family : fileType(file.original_filename).family;
  const facts = [
    family !== "image" && fileCaption(file, pages),
    downloading ? "Downloading…" : storage,
  ]
    .filter(Boolean)
    .join(" · ");
  const ticketHome = "home" in row && row.home?.kind === "ticket";
  const captionId = `attachment-row-${file.id}`;
  const unread = "opened" in row && !row.opened;
  function openFromMenu(event: Event, openPreview: () => void) {
    event.preventDefault();
    // Release the menu's focus trap before the preview mounts.
    flushSync(() => setActionsOpen(false));
    openPreview();
  }
  return (
    <Item asChild variant="navigator">
      <li
        className="attachment-mrow"
        data-open={open || undefined}
        onContextMenu={(event) => {
          event.preventDefault();
          primary.current?.focus();
          setActionsOpen(true);
        }}
      >
        <button
          ref={primary}
          type="button"
          data-slot="attachment-row"
          data-id={file.id}
          className="attachment-mrow-main"
          aria-label={file.display_name}
          aria-describedby={captionId}
          aria-current={open || undefined}
          {...roving}
          onClick={onOpen}
          aria-keyshortcuts={
            roving["aria-keyshortcuts"] + " Enter Shift+F10 ContextMenu"
          }
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              onOpen();
            } else if (
              event.key === "ContextMenu" ||
              (event.key === "F10" && event.shiftKey)
            ) {
              event.preventDefault();
              setActionsOpen(true);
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
              <span className="attachment-mrow-facts">
                {addedAt && time && (
                  <Tooltip content={formatDateTime(addedAt)}>
                    <time dateTime={addedAt}>{time}</time>
                  </Tooltip>
                )}
                {time && facts && " · "}
                {facts}
              </span>
              {context && (time || facts) ? " " : null}
              {context && (
                <span
                  className={homeInSet ? "sr-only" : "attachment-mrow-home"}
                  data-reference={ticketHome || undefined}
                >
                  {(time || facts) && "· "}
                  {context}
                </span>
              )}
            </span>
          </span>
        </button>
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
                <Ellipsis />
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
              <DropdownMenuItem
                onSelect={(event) => openFromMenu(event, onOpen)}
              >
                Open
              </DropdownMenuItem>
              <DropdownMenuItem
                onSelect={(event) => openFromMenu(event, onRename)}
              >
                Rename…
              </DropdownMenuItem>
              {menu}
            </DropdownMenuContent>
          </DropdownMenu>
        </span>
      </li>
    </Item>
  );
}
