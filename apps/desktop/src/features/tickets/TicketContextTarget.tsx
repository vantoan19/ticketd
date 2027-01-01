import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactElement,
} from "react";
import { lazyView } from "@/app/lazy-view";
import {
  ContextMenuTarget,
  type ContextRing,
} from "@/components/ui/context-menu-target";
import {
  focusableRecordTarget,
  openRecordTarget,
} from "@/lib/context-menu-policy";
import type { BrowseTicket, Project } from "@/lib/api/client";
import type { SubmitDuplicateOutcome } from "@/lib/api/outcome-decisions";
import { useSteady } from "@/lib/steady";
import { LazyBulkTagDialog, LazyDuplicates } from "./LazyPickers";
import { useTicketChanged } from "./open-ticket/changed";
import { LazyPublishDialog as PublishDialog } from "./LazyPublishDialog";
import type { BoardColumnSpec } from "./board-columns";
import { ticketsLabel, type PlanChoice } from "./ticket-actions-support";
import { useTicketTrash } from "./use-ticket-trash";
import type { BulkEdit } from "./useBulkEdit";

export const LazyTicketContextMenuBody = lazyView(() =>
  import("./TicketContextMenuBody").then(
    (module) => module.TicketContextMenuBody,
  ),
);

const preloadTicketContextMenu = () =>
  LazyTicketContextMenuBody.isLoaded()
    ? undefined
    : LazyTicketContextMenuBody.preload();

type Dialog =
  | { kind: "publish"; provider: string }
  | { kind: "duplicate"; submit?: SubmitDuplicateOutcome | undefined }
  | { kind: "tags" };

type PendingAction =
  | { kind: "dialog"; dialog: Dialog; opener: HTMLElement | null }
  | { kind: "trash"; opener: HTMLElement | null };

function TicketContextDialogs({
  ticket,
  bulk,
  pendingAction,
  onClearAction,
}: {
  ticket: BrowseTicket;
  bulk?: BulkEdit | undefined;
  pendingAction: PendingAction | null;
  onClearAction: () => void;
}) {
  const changed = useTicketChanged();
  const trash = useTicketTrash(changed);
  const opener = useRef<HTMLElement | null>(null);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [dialogOpen, setDialogOpen] = useState(false);

  const runAction = useSteady((action: PendingAction) => {
    opener.current = action.opener;
    if (action.kind === "trash") {
      void trash.setTrashed(ticket.reference, !ticket.trashed, {
        title: ticket.title,
        returnFocus: opener,
      });
      return;
    }
    setDialog(action.dialog);
    setDialogOpen(true);
  });

  useEffect(() => {
    if (!pendingAction) return;
    onClearAction();
    runAction(pendingAction);
  }, [pendingAction, onClearAction, runAction]);

  const handleDialogOpenChange = (next: boolean) => {
    if (!next) setDialogOpen(false);
  };

  return (
    <>
      {trash.dialog}
      {dialog?.kind === "publish" && (
        <PublishDialog
          open={dialogOpen}
          ticket={ticket}
          provider={dialog.provider}
          refresh={changed}
          onOpenChange={handleDialogOpenChange}
          onExitComplete={() => setDialog(null)}
          returnFocus={opener}
        />
      )}
      {dialog?.kind === "duplicate" && (
        <LazyDuplicates
          ticket={ticket}
          applyOutcome={dialog.submit}
          refresh={changed}
          open={dialogOpen}
          onOpenChange={handleDialogOpenChange}
          onExitComplete={() => setDialog(null)}
          returnFocus={opener}
          title={`Mark ${ticket.reference} as a duplicate`}
          description={`${ticket.reference} keeps its description and history and becomes Duplicate. Review what points at it.`}
        />
      )}
      {dialog?.kind === "tags" && bulk && (
        <LazyBulkTagDialog
          open={dialogOpen}
          onOpenChange={handleDialogOpenChange}
          onExitComplete={() => setDialog(null)}
          returnFocus={opener}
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
  getListed,
  open = false,
  ring = "row",
  onChooseStatus,
  onOpenChange,
  children,
}: {
  ticket: BrowseTicket;
  projects: Project[];
  plans: PlanChoice[];
  onOpen: () => void;
  /** The list's bulk selection; a Board has none. */
  bulk?: BulkEdit;
  /** The tickets the list shows, for the bulk menu's counts. */
  listed?: BrowseTicket[];
  /** Deferred reader for `listed` so list rows keep stable memo props. */
  getListed?: () => BrowseTicket[];
  /** The ticket is open in the detail pane. */
  open?: boolean;
  ring?: ContextRing;
  /** Changes the status the host's own way; see TicketActions. */
  onChooseStatus?: (status: BoardColumnSpec) => void;
  /** The menu opened or closed, for a host that reads more once it is open. */
  onOpenChange?: (open: boolean) => void;
  children: ReactElement;
}) {
  const [activated, setActivated] = useState(false);
  const [pendingAction, setPendingAction] = useState<PendingAction | null>(
    null,
  );
  const clearAction = useCallback(() => setPendingAction(null), []);
  const checked = bulk?.selection.includes(ticket.reference) ?? false;
  const smartBulk = Boolean(bulk && checked && bulk.selection.length >= 2);
  // Decided when the menu opens: a bulk change clears the selection, and the
  // menu must not turn into a single-ticket menu while it closes.
  const [bulkMenu, setBulkMenu] = useState(false);
  const showBulk = Boolean(bulk && bulkMenu);
  return (
    <>
      <ContextMenuTarget
        label={
          showBulk && bulk
            ? `${ticketsLabel(bulk.selection.length)} selected actions`
            : `${ticket.reference} actions`
        }
        ring={ring}
        selected={open || checked}
        indicators={Boolean(showBulk || smartBulk) || !ticket.trashed}
        preload={preloadTicketContextMenu}
        onOpenChange={(next) => {
          if (next) {
            setActivated(true);
            setBulkMenu(smartBulk);
          }
          onOpenChange?.(next);
        }}
        menu={() => (
          <LazyTicketContextMenuBody
            showBulk={showBulk}
            bulk={bulk}
            listed={getListed ? getListed() : listed}
            ticket={ticket}
            projects={projects}
            plans={plans}
            onOpen={onOpen}
            onChooseStatus={onChooseStatus}
            onAllTags={() =>
              setPendingAction({
                kind: "dialog",
                dialog: { kind: "tags" },
                opener: focusableRecordTarget(openRecordTarget()),
              })
            }
            onDuplicate={(submit) =>
              setPendingAction({
                kind: "dialog",
                dialog: { kind: "duplicate", submit },
                opener: focusableRecordTarget(openRecordTarget()),
              })
            }
            onPublish={(provider) =>
              setPendingAction({
                kind: "dialog",
                dialog: { kind: "publish", provider },
                opener: focusableRecordTarget(openRecordTarget()),
              })
            }
            onTrash={() =>
              setPendingAction({
                kind: "trash",
                opener: focusableRecordTarget(openRecordTarget()),
              })
            }
          />
        )}
      >
        {children}
      </ContextMenuTarget>
      {activated && (
        <TicketContextDialogs
          ticket={ticket}
          bulk={bulk}
          pendingAction={pendingAction}
          onClearAction={clearAction}
        />
      )}
    </>
  );
}
