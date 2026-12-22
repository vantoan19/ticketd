import { useId } from "react";
import { Unlink } from "lucide-react";
import { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Tooltip } from "@/components/ui/tooltip";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import {
  AttachmentActionRows,
  type AttachmentActions,
} from "@/features/attachments/AttachmentActionRows";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import { AttachmentPicker } from "@/features/attachments/AttachmentPicker";
import {
  AttachmentThumbnail,
  FileIcon,
} from "@/features/attachments/AttachmentThumbnail";
import { useMissing } from "@/features/attachments/attachment-missing";
import {
  useDriveType,
  type DriveType,
} from "@/features/attachments/drive-type";
import { fileType, stateWord } from "@/features/attachments/file-words";
import { formatSize } from "@/features/attachments/format-size";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import {
  useAvailability,
  type ThumbnailAvailability,
} from "@/features/sync-review/availability";
import { attachments, type Attachment } from "@/lib/api/attachments";
import type { Ticket } from "@/lib/api/client";
import type { Availability } from "@/lib/sync-review-api";
import type { TicketAttachmentsState } from "./use-ticket-attachments";
import { useDetachFile } from "./use-detach-file";

function attachmentSummary(
  file: Attachment,
  storage: Availability | undefined,
  missing: boolean,
  drive: DriveType | null,
) {
  if (file.kind === "external_reference") {
    return file.uploaded_copy
      ? "Google Drive · Uploaded copy"
      : drive
        ? `Google Drive · ${drive.word}`
        : "Google Drive";
  }
  const size = formatSize(file.size_bytes);
  if (missing && !stateWord(file)) return `Missing · ${size}`;
  const lead =
    stateWord(file) ??
    (storage?.state === "downloading"
      ? "Downloading…"
      : storage?.state === "not_downloaded"
        ? "Not downloaded"
        : fileType(file.original_filename).word);
  return `${lead} · ${size}`;
}

function AttachmentListRow({
  file,
  compact,
  storage,
  thumbnailStorage,
  onOpen,
  actionsOf,
}: {
  file: Attachment;
  compact: boolean;
  storage: Availability | undefined;
  thumbnailStorage: ThumbnailAvailability;
  onOpen: (file: Attachment) => void;
  actionsOf?: ((file: Attachment) => AttachmentActions) | undefined;
}) {
  const [ref, near] = useNearViewport<HTMLLIElement>();
  const missing = useMissing(
    file,
    thumbnailStorage.available,
    near && thumbnailStorage.current,
  );
  const drive = useDriveType(file, near);
  const summary = attachmentSummary(file, storage, missing, drive);
  const summaryId = useId();
  const row = (
    <li ref={ref} className="ticket-files-list-item">
      <button
        type="button"
        className="ticket-files-list-row"
        aria-label={file.display_name}
        aria-describedby={summaryId}
        onClick={() => onOpen(file)}
      >
        {compact ? (
          <FileIcon
            family={fileType(file.original_filename).family}
            className="ticket-files-list-icon"
          />
        ) : (
          <AttachmentThumbnail
            file={file}
            size="row"
            storage={thumbnailStorage}
          />
        )}
        <Tooltip content={file.display_name} overflowOnly>
          <span className="ticket-files-list-name">{file.display_name}</span>
        </Tooltip>
        <span id={summaryId} className="ticket-files-list-meta">
          {summary}
        </span>
      </button>
    </li>
  );
  return actionsOf ? (
    <ContextMenuTarget
      label={`Actions for ${file.display_name}`}
      ring="row"
      menu={() => <AttachmentActionRows actions={actionsOf(file)} />}
    >
      {row}
    </ContextMenuTarget>
  ) : (
    row
  );
}

/** Compact list rows for TicketFiles when switched to List mode. */
export function AttachmentListRows({
  files,
  compact,
  onOpen,
  actionsOf,
}: {
  files: Attachment[];
  compact: boolean;
  onOpen: (file: Attachment) => void;
  actionsOf?: ((file: Attachment) => AttachmentActions) | undefined;
}) {
  const availability = useAvailability(
    files
      .filter((file) => file.kind !== "external_reference")
      .map((file) => file.id),
  );
  return (
    <>
      {files.map((file) => (
        <AttachmentListRow
          key={file.id}
          file={file}
          compact={compact}
          storage={availability.of(file.id)}
          thumbnailStorage={availability.thumbnailFor(file.id)}
          onOpen={onOpen}
          actionsOf={actionsOf}
        />
      ))}
    </>
  );
}

/** The Attach file picker and a file's preview, with Detach from ticket. */
export function AttachmentDialogs({
  ticket,
  state,
  picker,
  onPickerChange,
  selected,
  onSelected,
  start,
  fallbackFocus,
}: {
  ticket: Ticket;
  state: TicketAttachmentsState;
  picker: boolean;
  onPickerChange: (open: boolean) => void;
  selected: Attachment | null;
  onSelected: (file: Attachment | null) => void;
  /** What the viewer opens into when a card's menu chose Rename… or Replace…. */
  start?: "rename" | "replace" | undefined;
  /** Where focus goes when the file that was open is gone (the Files heading). */
  fallbackFocus?: () => HTMLElement | null;
}) {
  const { error, setError, changed } = state;
  const { busy, detach } = useDetachFile({
    ticket,
    state,
    onDetached: () => onSelected(null),
    fallbackFocus,
  });
  return (
    <>
      <AttachmentPicker
        ticketReference={ticket.reference}
        open={picker}
        onOpenChange={onPickerChange}
        onPick={async (file, requestId) => {
          await attachments.setTicket(
            ticket.reference,
            file.id,
            true,
            requestId,
          );
          changed();
        }}
      />
      {selected && (
        <AttachmentPreview
          // One viewer for the whole walk: Previous and Next change `selected`,
          // and what opened it keeps focus and scroll for the way back.
          target={{ id: selected.id, initial: selected }}
          browse={{
            files: state.found ?? [],
            onSelect: (file) => {
              setError(null);
              onSelected(file);
            },
          }}
          onClose={() => onSelected(null)}
          {...(start && { start })}
          lockReplacementWhileWriting
          onReplace={
            ticket.trashed
              ? undefined
              : async (replacement, requestId) => {
                  await attachments.replaceTicket(
                    ticket.reference,
                    selected.id,
                    replacement.id,
                    requestId,
                  );
                  changed();
                }
          }
          {...(fallbackFocus && { fallbackFocus })}
          notice={error && <FailureAlert size="compact" failure={error} />}
          menuItems={
            !ticket.trashed && (
              <DropdownMenuItem
                variant="destructive"
                disabled={busy}
                onSelect={() => void detach(selected)}
              >
                <Unlink aria-hidden="true" />
                Detach from ticket
              </DropdownMenuItem>
            )
          }
        />
      )}
    </>
  );
}
