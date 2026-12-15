import { useStatusLine } from "@/components/ui/use-status-line";
import { useState } from "react";
import { Unlink } from "lucide-react";
import { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Tooltip } from "@/components/ui/tooltip";
import { describeFailure } from "@/lib/api/describe-failure";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import { AttachmentPicker } from "@/features/attachments/AttachmentPicker";
import { useMissing } from "@/features/attachments/attachment-missing";
import {
  useDriveType,
  type DriveType,
} from "@/features/attachments/drive-type";
import { fileType, stateWord } from "@/features/attachments/file-words";
import { formatSize } from "@/features/attachments/format-size";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { useAvailability } from "@/features/sync-review/availability";
import { attachments, type Attachment } from "@/lib/api/attachments";
import type { Ticket } from "@/lib/api/client";
import type { Availability } from "@/lib/sync-review-api";
import type { TicketAttachmentsState } from "./use-ticket-attachments";

function attachmentBadge(file: Attachment, drive: DriveType | null) {
  if (drive && file.kind === "external_reference") return `${drive.label} ↗`;
  const dot = file.original_filename.lastIndexOf(".");
  const extension =
    dot > 0 ? file.original_filename.slice(dot + 1).toUpperCase() : "";
  const word = extension && extension.length <= 5 ? extension : "FILE";
  return file.kind === "external_reference" ? `${word} ↗` : word;
}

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
  storage,
  storageKnown,
  onOpen,
}: {
  file: Attachment;
  storage: Availability | undefined;
  storageKnown: boolean;
  onOpen: (file: Attachment) => void;
}) {
  const [ref, near] = useNearViewport<HTMLLIElement>();
  const here =
    storageKnown && (storage === undefined || storage.state === "downloaded");
  const missing = useMissing(file, near && here);
  const drive = useDriveType(file, near);
  const badge = attachmentBadge(file, drive);
  const summary = attachmentSummary(file, storage, missing, drive);
  return (
    <li ref={ref} className="ticket-files-list-item">
      <button
        type="button"
        className="ticket-files-list-row"
        aria-label={file.display_name}
        onClick={() => onOpen(file)}
      >
        <span className="ticket-files-list-badge">{badge}</span>
        <Tooltip content={file.display_name} overflowOnly>
          <span className="ticket-files-list-name">{file.display_name}</span>
        </Tooltip>
        <span className="ticket-files-list-meta">{summary}</span>
      </button>
    </li>
  );
}

/** Compact list rows for TicketFiles when switched to List mode. */
export function AttachmentListRows({
  files,
  onOpen,
}: {
  files: Attachment[];
  onOpen: (file: Attachment) => void;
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
          storage={availability.of(file.id)}
          storageKnown={availability.known}
          onOpen={onOpen}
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
  fallbackFocus,
}: {
  ticket: Ticket;
  state: TicketAttachmentsState;
  picker: boolean;
  onPickerChange: (open: boolean) => void;
  selected: Attachment | null;
  onSelected: (file: Attachment | null) => void;
  /** Where focus goes when the file that was open is gone (the Files heading). */
  fallbackFocus?: () => HTMLElement | null;
}) {
  const [busy, setBusy] = useState(false);
  const statusLine = useStatusLine();
  const { error, setError, changed } = state;
  async function detach(file: Attachment) {
    setBusy(true);
    setError(null);
    try {
      await attachments.setTicket(
        ticket.reference,
        file.id,
        false,
        crypto.randomUUID(),
      );
      onSelected(null);
      const refreshed = changed();
      // The viewer returns focus to the card that opened it, which is still on
      // screen until the files are read again. If that was the detached file the
      // card goes then, and focus with it: land on the heading instead.
      void refreshed.then(() => {
        const active = document.activeElement;
        if (!active || active === document.body)
          fallbackFocus?.()?.focus({ preventScroll: true });
      });
      const restoreId = crypto.randomUUID();
      statusLine.show({
        message: `Detached ${file.display_name}`,
        undo: async () => {
          await attachments.setTicket(
            ticket.reference,
            file.id,
            true,
            restoreId,
          );
          changed();
        },
      });
    } catch (reason) {
      setError(describeFailure(reason, "detach the file"));
    } finally {
      setBusy(false);
    }
  }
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
