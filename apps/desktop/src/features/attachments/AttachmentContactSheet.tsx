import { useContext, useId, useLayoutEffect, useRef } from "react";
import {
  ArrowLeft,
  Ellipsis,
  ExternalLink,
  FileText,
  GalleryHorizontalEnd,
  Layers,
  Link,
  List,
  X,
} from "lucide-react";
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
import { useCopy } from "@/components/ui/use-copy";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { useAvailability } from "@/features/sync-review/availability";
import { TicketNavigation } from "@/features/tickets/navigation";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { Attachment, AttachmentBrowseRow } from "@/lib/api/attachments";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { AttachmentThumbnailFrame } from "./AttachmentThumbnail";
import { useNearStill } from "./attachment-still";
import type { AttachmentStack } from "./attachment-list-entries";
import { fileType } from "./file-words";
import { formatSize } from "./format-size";
import "./attachment-contact-sheet.css";

type Source = AttachmentStack["source"];

export function AttachmentContactSheet({
  source,
  rows,
  failure,
  onRetry,
  onBrowse,
  onSelect,
  onBack,
  backLabel,
  onClose,
  onOpenPlan,
}: {
  source: Source;
  rows: readonly AttachmentBrowseRow[] | undefined;
  failure: FailureDescription | null | undefined;
  onRetry: () => void;
  onBrowse: (file: Attachment) => void;
  onSelect: (file: Attachment) => void;
  onBack: () => void;
  backLabel: string;
  onClose?: () => void;
  onOpenPlan?: ((id: string) => void) | undefined;
}) {
  const heading = useRef<HTMLHeadingElement>(null);
  const titleId = useId();
  useLayoutEffect(() => {
    heading.current?.focus({ preventScroll: true });
  }, [source.id]);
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
  const { copy, copied, error } = useCopy();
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
          <IconButton label={backLabel} onClick={onBack}>
            <ArrowLeft />
          </IconButton>
        }
        titleEditor={
          <span className="attachment-contact-heading">
            {source.kind === "ticket" ? (
              <>
                <StatusIcon status={source.status} />
                <Reference>{source.reference}</Reference>
              </>
            ) : source.kind === "plan" ? (
              <Layers aria-hidden="true" />
            ) : (
              <FileText aria-hidden="true" />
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
              icon={<GalleryHorizontalEnd aria-hidden="true" />}
              label="Go through all"
              variant="default"
              disabled={!first}
              onClick={() => first && onBrowse(first)}
            />
            {navigate && (
              <PaneHeaderButton
                icon={<ExternalLink aria-hidden="true" />}
                label={openLabel}
                onClick={() => {
                  onClose?.();
                  navigate(target);
                }}
              />
            )}
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <IconButton label="More actions">
                  <Ellipsis />
                </IconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuGroup>
                  <DropdownMenuItem
                    onSelect={() =>
                      void copy("link", `ticketd://${source.kind}/${target}`)
                    }
                  >
                    <Link /> Copy link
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
                    <List /> Copy file names
                  </DropdownMenuItem>
                </DropdownMenuGroup>
              </DropdownMenuContent>
            </DropdownMenu>
            {onClose && (
              <IconButton label="Close" onClick={onClose}>
                <X />
              </IconButton>
            )}
          </>
        }
      />
      <span className="sr-only" role="status">
        {copied ? `Copied ${copied}` : error}
      </span>
      {failure && <FailureAlert failure={failure} onRetry={onRetry} />}
      {rows?.length ? (
        <ContactSheetTiles rows={rows} onSelect={onSelect} />
      ) : !failure ? (
        <EmptyState
          size="hint"
          className="flex-1"
          {...(!rows && { role: "status" as const })}
          title={rows ? "No files in this home" : "Loading files…"}
        />
      ) : null}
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
  return (
    <div className="attachment-contact-scroll">
      <ul
        className="attachment-contact-grid"
        data-many={rows.length > 4 || undefined}
        aria-label="Contact sheet files"
      >
        {rows.map(({ attachment: file, family }) => {
          const state = availability.of(file.id)?.state;
          return (
            <li key={file.id}>
              <ContactSheetTile
                file={file}
                family={family}
                available={
                  availability.known &&
                  state !== "not_downloaded" &&
                  state !== "downloading"
                }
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
  file,
  family,
  available,
  onSelect,
}: {
  file: Attachment;
  family: AttachmentBrowseRow["family"];
  available: boolean;
  onSelect: (file: Attachment) => void;
}) {
  const captionId = useId();
  const thumbnail = useNearStill(file, available, "picture-or-pdf");
  const type = fileType(file.original_filename);
  const pages = thumbnail.still?.kind === "pdf" ? thumbnail.still.pages : null;
  const facts = [
    type.word.replace(/ archive$/, ""),
    pages
      ? `${pages} ${pages === 1 ? "page" : "pages"}`
      : file.size_bytes !== null && formatSize(file.size_bytes),
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <button
      type="button"
      className="attachment-contact-tile"
      aria-label={file.display_name}
      aria-describedby={captionId}
      onClick={() => onSelect(file)}
    >
      <AttachmentThumbnailFrame family={family} size="contact" {...thumbnail} />
      <span className="attachment-contact-caption">
        <Tooltip content={file.display_name} overflowOnly>
          <span className="attachment-contact-name">{file.display_name}</span>
        </Tooltip>
        <small id={captionId}>{facts}</small>
      </span>
    </button>
  );
}
