import { useContext, useId, useLayoutEffect, useRef } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader, PaneHeaderButton } from "@/components/ui/list-header";
import { Reference } from "@/components/ui/reference";
import { Tooltip } from "@/components/ui/tooltip";
import { Skeleton } from "@/components/ui/skeleton";
import { StatusLineRegion } from "@/components/ui/status-line";
import { useStatusLine } from "@/components/ui/use-status-line";
import { writeClipboard } from "@/lib/clipboard";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import {
  useAvailability,
  type ThumbnailAvailability,
} from "@/features/sync-review/availability";
import { TicketNavigation } from "@/features/tickets/navigation";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { Attachment, AttachmentBrowseRow } from "@/lib/api/attachments";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { AttachmentThumbnailFrame } from "./AttachmentThumbnail";
import { FittedFilename } from "./FittedFilename";
import { useNearStill } from "./attachment-still";
import type { AttachmentStack } from "./attachment-list-entries";
import { extensionLabel, fileCaption } from "./file-words";
import { formatSize } from "./format-size";
import "./attachment-contact-sheet.css";

type Source = AttachmentStack["source"];

type ContactSheetProps = {
  source: Source;
  rows: readonly AttachmentBrowseRow[] | undefined;
  failure: FailureDescription | null | undefined;
  onRetry: () => void;
  emptyTitle?: string;
  onBrowse: (file: Attachment) => void;
  onSelect: (file: Attachment) => void;
  onBack: () => void;
  backLabel: string;
  onClose?: () => void;
  onOpenPlan?: ((id: string) => void) | undefined;
};

export function AttachmentContactSheet(props: ContactSheetProps) {
  return (
    <StatusLineRegion>
      <ContactSheet {...props} />
    </StatusLineRegion>
  );
}

function ContactSheet({
  source,
  rows,
  failure,
  onRetry,
  emptyTitle = "No files in this home",
  onBrowse,
  onSelect,
  onBack,
  backLabel,
  onClose,
  onOpenPlan,
}: ContactSheetProps) {
  const heading = useRef<HTMLHeadingElement>(null);
  const titleId = useId();
  const sourceKey = `${source.kind}:${source.id}`;
  useLayoutEffect(() => {
    heading.current?.focus({ preventScroll: true });
  }, [sourceKey]);
  const openTicket = useContext(TicketNavigation);
  const openDocument = useContext(DocumentNavigation);
  const openPlan = useContext(PlanNavigation);
  const target = source.kind === "ticket" ? source.reference : source.id;
  const navigate =
    source.kind === "ticket"
      ? openTicket
      : source.kind === "document"
        ? openDocument
        : (onOpenPlan ?? openPlan);
  const openLabel =
    source.kind === "ticket"
      ? "Open ticket"
      : source.kind === "document"
        ? "Open Document"
        : "Open Plan";
  const { show } = useStatusLine();
  async function copy(label: string, text: string) {
    const failure = await writeClipboard(text);
    if (failure)
      show({ tone: "error", message: `Couldn't copy ${label}. ${failure}.` });
    else show({ message: `Copied ${label}` });
  }
  const first = rows?.[0]?.attachment;
  const count = rows?.length ?? 0;
  const size = rows?.reduce(
    (total, { attachment }) => total + (attachment.size_bytes ?? 0),
    0,
  );
  return (
    <section className="attachment-contact-sheet" aria-labelledby={titleId}>
      <PaneHeader
        title={source.title}
        titleLevel={2}
        leading={
          <IconButton label={backLabel} size="icon-compact" onClick={onBack}>
            <DesktopIcon name="ArrowLeft" />
          </IconButton>
        }
        titleEditor={
          <span className="attachment-contact-heading">
            {source.kind === "ticket" ? (
              <>
                <StatusIcon
                  status={source.status}
                  own={source.project_status}
                />
                <Reference>{source.reference}</Reference>
              </>
            ) : source.kind === "plan" ? (
              <DesktopIcon name="Layers" />
            ) : (
              <DesktopIcon name="FileText" />
            )}
            <Tooltip content={source.title} overflowOnly>
              <h2 id={titleId} ref={heading} tabIndex={-1}>
                {source.title}
              </h2>
            </Tooltip>
          </span>
        }
        actions={
          <>
            {size !== undefined && (
              <span className="attachment-contact-summary">
                {count} {count === 1 ? "file" : "files"} · {formatSize(size)}
              </span>
            )}
            <PaneHeaderButton
              icon={<DesktopIcon name="GalleryHorizontalEnd" />}
              label="Go through all"
              variant="default"
              disabled={!first}
              onClick={() => first && onBrowse(first)}
            />
            {navigate && (
              <PaneHeaderButton
                icon={<DesktopIcon name="ExternalLink" />}
                label={openLabel}
                variant="outline"
                size="compact"
                onClick={() => {
                  onClose?.();
                  navigate(target);
                }}
              />
            )}
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <IconButton label="More actions" size="icon-compact">
                  <DesktopIcon name="Ellipsis" />
                </IconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuGroup>
                  <DropdownMenuItem
                    onSelect={() =>
                      void copy("link", `ticketd://${source.kind}/${target}`)
                    }
                  >
                    <DesktopIcon name="Link" /> Copy link
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    disabled={!first}
                    onSelect={() =>
                      void copy(
                        "file names",
                        rows
                          ?.map(({ attachment }) => attachment.display_name)
                          .join("\n") ?? "",
                      )
                    }
                  >
                    <DesktopIcon name="List" /> Copy file names
                  </DropdownMenuItem>
                </DropdownMenuGroup>
              </DropdownMenuContent>
            </DropdownMenu>
            {onClose && (
              <IconButton label="Close" size="icon-compact" onClick={onClose}>
                <DesktopIcon name="X" />
              </IconButton>
            )}
          </>
        }
      />
      {failure && <FailureAlert failure={failure} onRetry={onRetry} />}
      {rows?.length ? (
        <ContactSheetTiles key={sourceKey} rows={rows} onSelect={onSelect} />
      ) : failure ? null : rows ? (
        <EmptyState size="hint" className="flex-1" title={emptyTitle} />
      ) : (
        <div className="attachment-contact-scroll">
          <div role="status">
            <span className="sr-only">Loading files</span>
            <div aria-hidden="true" className="attachment-contact-grid">
              {[0, 1, 2, 3].map((index) => (
                <div key={index}>
                  <div className="attachment-contact-placeholder">
                    <Skeleton />
                  </div>
                  <div className="attachment-contact-caption">
                    <Skeleton className="h-3 w-3/4" />
                    <Skeleton className="h-3 w-1/2" />
                  </div>
                </div>
              ))}
            </div>
          </div>
        </div>
      )}
    </section>
  );
}

function ContactSheetTiles({
  rows,
  onSelect,
}: {
  rows: readonly AttachmentBrowseRow[];
  onSelect: (file: Attachment) => void;
}) {
  const availability = useAvailability(
    rows
      .filter(({ attachment }) => attachment.kind === "local_snapshot")
      .map(({ attachment }) => attachment.id),
  );
  const storageFailure = availability.failedRead();
  return (
    <div className="attachment-contact-scroll">
      {storageFailure && <FailureAlert size="compact" {...storageFailure} />}
      <ul
        className="attachment-contact-grid"
        data-many={rows.length > 4 || undefined}
        aria-label="Contact sheet files"
      >
        {rows.map((row) => {
          return (
            <li key={row.attachment.id}>
              <ContactSheetTile
                row={row}
                storage={availability.thumbnailFor(row.attachment.id)}
                onSelect={onSelect}
              />
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function ContactSheetTile({
  row,
  storage,
  onSelect,
}: {
  row: AttachmentBrowseRow;
  storage: ThumbnailAvailability;
  onSelect: (file: Attachment) => void;
}) {
  const { attachment: file, family } = row;
  const captionId = useId();
  const thumbnail = useNearStill(file, "picture-or-pdf", storage);
  const pages =
    row.pdf_pages ??
    (thumbnail.still?.kind === "pdf" ? thumbnail.still.pages : null);
  return (
    <button
      type="button"
      className="attachment-contact-tile"
      aria-label={file.display_name}
      aria-describedby={captionId}
      onClick={() => onSelect(file)}
    >
      <AttachmentThumbnailFrame
        family={family}
        size="contact"
        fallbackLabel={extensionLabel(file.original_filename)}
        {...thumbnail}
      />
      <span className="attachment-contact-caption">
        <FittedFilename
          className="attachment-contact-name"
          name={file.display_name}
        />
        <small id={captionId}>{fileCaption(file, pages)}</small>
      </span>
    </button>
  );
}
