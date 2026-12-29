import { useInboxTriage } from "./inbox-triage-context";
import { useHeld } from "./use-pane-motion";
import { EmptyState } from "@/components/ui/empty-state";
import { Kbd } from "@/components/ui/kbd";
import { StatusLineRegion } from "@/components/ui/status-line";
import { LazyTicketDetails } from "@/features/tickets/LazyTicketDetails";
import type { MentionTarget } from "@/features/tickets/Backlinks";
import type { TicketWorkspace } from "@/features/tickets/useTicketWorkspace";

/**
 * The selected ticket's detail, with a note when it is outside the results,
 * and the detail pane's own status line.
 */
export function TicketDetailPane({
  workspace,
  hidden = false,
  expanded: expandedNow,
  inboxTarget,
  onExpand,
  onReturn,
  onSelect,
  context = "list",
  overview,
  leaving = false,
  peek = false,
  beside = false,
  backTo,
}: {
  workspace: TicketWorkspace;
  hidden?: boolean;
  /**
   * The ticket was just closed and the pane is fading out. It keeps showing
   * that ticket, as it was, instead of the empty state it would become.
   */
  leaving?: boolean;
  peek?: boolean;
  /** Opened from a Chat or the Flow beside it: there is no list to walk. */
  beside?: boolean;
  /** What the way back names where the ticket replaces its origin. */
  backTo?: string;
  /** Opened from the Inbox: no list position, no "outside the results". */
  context?: "list" | "inbox";
  overview?: {
    position: TicketWorkspace["position"];
    onAdjacent: (direction: 1 | -1) => void;
    loaded: boolean;
  };
  expanded: boolean;
  inboxTarget: { reference: string; id: string; key: number } | null;
  onExpand: () => void;
  onReturn: () => void;
  onSelect: (reference: string | null, mention?: MentionTarget) => void;
}) {
  const triage = useInboxTriage();
  const {
    mention,
    loading,
    queryError,
    tickets,
    opened,
    projects,
    plans,
    openAdjacent,
  } = workspace;
  // `expanded` is held with the ticket: closing from full width clears it at
  // once, and the document would re-lay out at the split's width as it fades.
  const { selected, position, expanded } = useHeld(
    {
      expanded: expandedNow,
      selected: workspace.selected,
      position:
        context === "inbox"
          ? (triage?.position ?? null)
          : overview
            ? overview.position
            : workspace.layout === "board"
              ? null
              : workspace.position,
    },
    leaving,
  );
  const hasAdjacent =
    !beside && (!peek || workspace.layout !== "board" || Boolean(position));
  const resultTickets =
    workspace.layout === "board"
      ? workspace.board.columns.flatMap((column) => column.tickets)
      : tickets;
  const resultLoading =
    workspace.layout === "board"
      ? workspace.board.columns.some((column) => column.loading)
      : loading;
  if (selected === null && opened.length === 0 && !triage?.selection) {
    return (
      <StatusLineRegion>
        <section
          className="ticket-detail main-object-main"
          data-empty=""
          aria-label="Ticket details"
          inert={leaving || undefined}
        >
          <div className="detail-scroll q-scroll">
            <EmptyState
              size="hint"
              title="Select a ticket to read it here"
              footnote={
                <>
                  <Kbd>↑</Kbd>
                  <Kbd>↓</Kbd> move <Kbd>Enter</Kbd> open
                </>
              }
            />
          </div>
        </section>
      </StatusLineRegion>
    );
  }
  return (
    <StatusLineRegion>
      <LazyTicketDetails
        hidden={hidden}
        outsideResults={Boolean(
          !beside &&
          context === "list" &&
          selected &&
          (overview
            ? overview.loaded && !position
            : !resultLoading &&
              !queryError &&
              !resultTickets.some((ticket) => ticket.reference === selected)),
        )}
        expanded={expanded}
        onExpand={onExpand}
        onReturn={onReturn}
        selected={selected}
        mention={mention}
        inboxTarget={inboxTarget}
        setSelected={onSelect}
        opened={opened}
        onMentionReady={workspace.markMentionReady}
        onClearMention={workspace.clearMention}
        readReviewQueue={workspace.readReviewQueue}
        preview={resultTickets.find((ticket) => ticket.reference === selected)}
        projects={projects}
        plans={plans}
        position={beside ? null : position}
        leaving={leaving}
        peek={peek}
        {...(hasAdjacent && {
          onAdjacent:
            context === "inbox"
              ? (triage?.adjacent ?? openAdjacent)
              : (overview?.onAdjacent ?? openAdjacent),
        })}
        returnLabel={context === "inbox" ? "Inbox" : workspace.scopeName}
        {...(backTo && { backTo })}
      />
    </StatusLineRegion>
  );
}
