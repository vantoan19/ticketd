import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useContext, type ReactNode } from "react";
import { RecordLink } from "@/components/ui/record-link";
import { Time } from "@/components/ui/time";
import { DocumentNavigation } from "@/features/documents/navigation";
import { storageWord } from "@/features/sync-review/availability";
import { TicketNavigation } from "@/features/tickets/navigation";
import { DriveReferenceDetails } from "./DriveReferenceDetails";
import { fileType } from "./file-words";
import { formatSize } from "./format-size";
import type { Preview } from "./use-attachment-preview";

/** Where a file is used, as the "Used in" list names each place. */
const usageKinds: Record<string, string> = {
  ticket_attachment: "Attached to the ticket",
  ticket_body: "Ticket description",
  document_body: "Document",
  activity_brief: "Update details",
  plan_attachment: "Attached to the Plan",
  note_body: "Note",
  plan_update_brief: "Plan update",
  draft: "Unsaved draft",
  undo: "Kept for Undo",
};

/** The file's metadata and the places that use it. */
export function PreviewFacts({
  preview,
  onNavigate,
  tags,
}: {
  preview: Preview;
  onNavigate?: (() => void) | undefined;
  tags?: ReactNode;
}) {
  const { file, info, external, uploadedCopy, attempt, pictureSize } = preview;
  const openDocument = useContext(DocumentNavigation);
  const openTicket = useContext(TicketNavigation);
  if (!file) return null;
  const type = fileType(file.original_filename, info?.media_type);
  const usage = info?.usage;
  const pages =
    info?.html_bundle?.pages.length ?? preview.bundlePages(file.locator);
  const facts = (
    <dl className="attachment-facts">
      <dt>Added</dt>
      <dd>
        {file.added_at ? (
          <Time value={file.added_at} />
        ) : (
          <span className="attachment-facts-muted">Not recorded</span>
        )}
      </dd>
      {external ? (
        <DriveReferenceDetails
          id={file.id}
          revision={attempt}
          uploadedCopy={uploadedCopy}
        />
      ) : (
        <>
          <dt>Size</dt>
          <dd>
            {file.size_bytes != null
              ? formatSize(file.size_bytes)
              : "Not recorded"}
          </dd>
          <dt>Type</dt>
          <dd>
            {pages === undefined
              ? info?.html_bundle_pending
                ? "ZIP archive"
                : type.word
              : `HTML bundle · ${pages} ${pages === 1 ? "page" : "pages"}`}
            {pictureSize &&
              ` · ${pictureSize.width} × ${pictureSize.height} px`}
          </dd>
          {preview.availabilityKnown && (
            <>
              <dt>Stored</dt>
              <dd>
                {preview.availabilityOmitted
                  ? "Unavailable"
                  : storageWord(preview.stored)}
              </dd>
            </>
          )}
        </>
      )}
      <dt>Original name</dt>
      <dd
        className="attachment-facts-name"
        data-same-name={
          file.original_filename === file.display_name || undefined
        }
      >
        {file.original_filename}
      </dd>
      {(info?.html || info?.html_bundle || pages !== undefined) && (
        <>
          <dt>Preview</dt>
          <dd>Isolated sandbox · Interactive &amp; online</dd>
        </>
      )}
    </dl>
  );
  const uses = (
    <section className="attachment-preview-usage">
      <h3>{usage?.total ? `Used in ${usage.total}` : "Used in"}</h3>
      {!usage ? (
        <span className="attachment-facts-muted">…</span>
      ) : usage.total === 0 ? (
        <span>
          {usage.legacy_drafts_pending ? "Kept for recovery" : "Unused"}
        </span>
      ) : (
        <ul className="attachment-uses" aria-label="Attachment usage">
          {usage.entries.map((entry) => {
            const icon =
              entry.target?.kind === "ticket" ? "Ticket" : "FileText";
            return (
              <li key={`${entry.kind}:${entry.owner}`}>
                <DesktopIcon name={icon} size="inherit" />
                <div>
                  {(entry.target?.kind === "ticket" && openTicket) ||
                  (entry.target?.kind === "document" && openDocument) ? (
                    <RecordLink
                      onClick={() => {
                        onNavigate?.();
                        if (entry.target?.kind === "ticket")
                          openTicket?.(entry.target.id);
                        else if (entry.target?.kind === "document")
                          openDocument?.(entry.target.id);
                      }}
                    >
                      {entry.label}
                    </RecordLink>
                  ) : (
                    <span>{entry.label}</span>
                  )}
                  <small>
                    {usageKinds[entry.kind] ?? entry.kind}
                    {entry.trashed ? " · In Trash" : ""}
                  </small>
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
  return (
    <div className="attachment-preview-facts">
      {!tags && facts}
      {uses}
      {tags}
      {tags && facts}
    </div>
  );
}
