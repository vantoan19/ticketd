import { useState, type ReactElement } from "react";
import {
  ContextMenuTarget,
  type ContextRing,
} from "@/components/ui/context-menu-target";
import type { Project, Ticket } from "@/lib/api/client";
import { BulkActions } from "./bulk-ticket-actions";
import { BulkTagDialog } from "./BulkTagDialog";
import { Duplicates } from "./Duplicates";
import { useTicketChanged } from "./open-ticket";
import { PublishDialog } from "./PublishToSource";
import { TicketActions } from "./ticket-actions";
import { ticketsLabel, type PlanChoice } from "./ticket-actions-support";
import type { BulkEdit } from "./useBulkEdit";

type Dialog =
  | { kind: "publish"; provider: string }
  | { kind: "duplicate" }
  | { kind: "tags" };

/**
 * A ticket's list row or Board card, with its right-click menu. Right-click
 * rings the record and opens the menu without opening the ticket or touching
 * the checkboxes. With two or more tickets checked, a checked row opens the
 * bulk menu; any other row acts on itself alone.
 */
export function TicketContextTarget({
  ticket,
  projects,
  plans,
  onOpen,
  bulk,
  listed = [],
  open = false,
  ring = "row",
  onChooseStatus,
  onOpenChange,
  children,
}: {
  ticket: Ticket;
  projects: Project[];
  plans: PlanChoice[];
  onOpen: () => void;
  /** The list's bulk selection; a Board has none. */
  bulk?: BulkEdit;
  /** The tickets the list shows, for the bulk menu's counts. */
  listed?: Ticket[];
  /** The ticket is open in the detail pane. */
  open?: boolean;
  ring?: ContextRing;
  /** Changes the status the host's own way; see TicketActions. */
  onChooseStatus?: (status: string) => void;
  /** The menu opened or closed, for a host that reads more once it is open. */
  onOpenChange?: (open: boolean) => void;
  children: ReactElement;
}) {
  const changed = useTicketChanged();
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const checked = bulk?.selection.includes(ticket.reference) ?? false;
  const smartBulk = Boolean(bulk && checked && bulk.selection.length >= 2);
  // Decided when the menu opens: a bulk change clears the selection, and the
  // menu must not turn into a single-ticket menu while it closes.
  const [bulkMenu, setBulkMenu] = useState(false);
  const showBulk = bulk && bulkMenu;
  return (
    <>
      <ContextMenuTarget
        label={
          showBulk
            ? `${ticketsLabel(bulk.selection.length)} selected actions`
            : `${ticket.reference} actions`
        }
        ring={ring}
        selected={open || checked}
        indicators={Boolean(showBulk || smartBulk) || !ticket.trashed}
        onOpenChange={(next) => {
          if (next) setBulkMenu(smartBulk);
          onOpenChange?.(next);
        }}
        menu={() =>
          showBulk ? (
            <BulkActions
              bulk={bulk}
              listed={listed}
              projects={projects}
              plans={plans}
              onAllTags={() => setDialog({ kind: "tags" })}
            />
          ) : (
            <TicketActions
              ticket={ticket}
              projects={projects}
              plans={plans}
              onOpen={onOpen}
              {...(onChooseStatus && { onChooseStatus })}
              onDuplicate={() => setDialog({ kind: "duplicate" })}
              onPublish={(provider) => setDialog({ kind: "publish", provider })}
            />
          )
        }
      >
        {children}
      </ContextMenuTarget>
      {dialog?.kind === "publish" && (
        <PublishDialog
          ticket={ticket}
          provider={dialog.provider}
          refresh={changed}
          onOpenChange={(next) => !next && setDialog(null)}
        />
      )}
      {dialog?.kind === "duplicate" && (
        <Duplicates
          ticket={ticket}
          refresh={changed}
          open
          onOpenChange={(next) => !next && setDialog(null)}
          title={`Mark ${ticket.reference} as a duplicate`}
          description={`${ticket.reference} keeps its description and history and becomes Duplicate. Review what points at it.`}
        />
      )}
      {dialog?.kind === "tags" && bulk && (
        <BulkTagDialog
          open
          onOpenChange={(next) => !next && setDialog(null)}
          count={bulk.selection.length}
          mode="add"
          onApply={(_mode, tag) =>
            void bulk.applyOrganization(
              { add_tags: [tag] },
              `Added tag “${tag}” to ${ticketsLabel(bulk.selection.length)}`,
            )
          }
        />
      )}
    </>
  );
}
