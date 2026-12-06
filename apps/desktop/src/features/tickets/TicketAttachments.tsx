import { Unlink } from "lucide-react";
import { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import { AttachmentPicker } from "@/features/attachments/AttachmentPicker";
import { attachments, type Attachment } from "@/lib/api/attachments";
import type { Ticket } from "@/lib/api/client";
import type { TicketAttachmentsState } from "./use-ticket-attachments";
import { useDetachFile } from "./use-detach-file";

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
