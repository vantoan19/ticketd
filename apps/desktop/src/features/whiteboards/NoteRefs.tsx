import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Tooltip } from "@/components/ui/tooltip";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { NoteLink } from "./note-links";

function Face({ link }: { link: NoteLink }) {
  return (
    <>
      {link.kind === "ticket" ? (
        <StatusIcon
          status={link.status ?? "Todo"}
          own={link.project_status}
          size={14}
          decorative
        />
      ) : (
        <DesktopIcon name="FileText" size={14} />
      )}
      <span>
        {link.label}
        {link.trashed ? " · In Trash" : ""}
      </span>
    </>
  );
}

/**
 * What was made from a note, under its text. Without `onOpen` (Scratchpad's
 * card) they only name it: a click there belongs to the note.
 */
export function NoteRefs({
  links,
  onOpen,
}: {
  links: readonly NoteLink[];
  onOpen?: ((link: NoteLink) => void) | undefined;
}) {
  return links.map((link) =>
    onOpen ? (
      <Tooltip key={link.record_id} content={link.title}>
        <button
          type="button"
          className="wb-ref nodrag nopan"
          // The card's own click selects the note.
          onClick={(event) => {
            event.stopPropagation();
            onOpen(link);
          }}
          onDoubleClick={(event) => event.stopPropagation()}
        >
          <Face link={link} />
        </button>
      </Tooltip>
    ) : (
      <span key={link.record_id} className="wb-ref">
        <Face link={link} />
      </span>
    ),
  );
}
