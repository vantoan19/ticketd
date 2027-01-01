import type { BrowseTicket, Project } from "@/lib/api/client";
import type { SubmitDuplicateOutcome } from "@/lib/api/outcome-decisions";
import { BulkActions } from "./bulk-ticket-actions";
import { TicketActions } from "./ticket-actions";
import type { BoardColumnSpec } from "./board-columns";
import type { PlanChoice } from "./ticket-actions-support";
import type { BulkEdit } from "./useBulkEdit";

export function TicketContextMenuBody({
  showBulk,
  bulk,
  listed,
  ticket,
  projects,
  plans,
  onOpen,
  onChooseStatus,
  onAllTags,
  onDuplicate,
  onPublish,
  onTrash,
}: {
  showBulk: boolean;
  bulk?: BulkEdit | undefined;
  listed: BrowseTicket[];
  ticket: BrowseTicket;
  projects: Project[];
  plans: PlanChoice[];
  onOpen: () => void;
  onChooseStatus?: ((status: BoardColumnSpec) => void) | undefined;
  onAllTags: () => void;
  onDuplicate: (submit?: SubmitDuplicateOutcome) => void;
  onPublish: (provider: string) => void;
  onTrash: () => void;
}) {
  if (showBulk && bulk) {
    return (
      <BulkActions
        bulk={bulk}
        listed={listed}
        projects={projects}
        plans={plans}
        onAllTags={onAllTags}
      />
    );
  }
  return (
    <TicketActions
      ticket={ticket}
      projects={projects}
      plans={plans}
      onOpen={onOpen}
      {...(onChooseStatus && { onChooseStatus })}
      onDuplicate={onDuplicate}
      onPublish={onPublish}
      onTrash={onTrash}
    />
  );
}
