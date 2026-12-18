import { ArrowUpRight, Check, Copy, Unlink } from "lucide-react";
import {
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
} from "@/components/ui/context-menu";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { useCopyText } from "@/components/ui/use-copy-text";
import { RecordLink } from "@/components/ui/record-link";
import { Reference } from "@/components/ui/reference";
import { Tooltip } from "@/components/ui/tooltip";
import type { Ticket } from "@/lib/api/client";
import { historyClient } from "@/lib/api/history";
import { formatDateTime, relativeDateTime } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { read, skip, useRead } from "@/lib/workspace-reads";
import { SourceLink } from "./SourceLink";
import { useOpenTicket } from "./open-ticket";
import { externalSource } from "./ticket-source";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";

/**
 * The parent line above the title. Right-click, Shift+F10 or the ContextMenu
 * key opens Open, Copy reference and, where it can be removed, Remove parent
 * (its Undo is on the status line).
 */
export function TicketParentLine({
  parent,
  select,
  onRemove,
}: {
  parent: NonNullable<Ticket["parent"]>;
  select: (reference: string, options?: RecordClickOptions) => void;
  onRemove?: () => void;
}) {
  const copy = useCopyText();
  return (
    <div className="ticket-parent-line">
      <ContextMenuTarget
        label={`${parent.reference} actions`}
        ring="chip"
        menu={() => (
          <>
            <ContextMenuItem onSelect={() => select(parent.reference)}>
              <ArrowUpRight aria-hidden />
              Open
              <ContextMenuShortcut>↵</ContextMenuShortcut>
            </ContextMenuItem>
            <ContextMenuItem
              onSelect={() => copy("reference", parent.reference)}
            >
              <Copy aria-hidden />
              Copy reference
            </ContextMenuItem>
            {onRemove && (
              <>
                <ContextMenuSeparator />
                <ContextMenuItem variant="destructive" onSelect={onRemove}>
                  <Unlink aria-hidden />
                  Remove parent
                </ContextMenuItem>
              </>
            )}
          </>
        )}
      >
        <RecordLink
          role="link"
          variant="context"
          aria-label={`${parent.reference} ${parent.title}${parent.trashed ? ", in Trash" : ""}`}
          onClick={(event) => {
            if (isPromoteClick(event)) {
              select(parent.reference, { promote: true });
            } else {
              select(parent.reference);
            }
          }}
        >
          <span aria-hidden="true">↰</span>
          <Reference>{parent.reference}</Reference>
          <span data-slot="record-title">{parent.title}</span>
        </RecordLink>
      </ContextMenuTarget>
    </div>
  );
}

const doneTime = read({
  key: "ticket-done-time",
  async call(reference: string) {
    const history = await historyClient.list(reference);
    return (
      history
        .reverse()
        .find((entry) => entry.kind === "status" && entry.to_value === "Done")
        ?.timestamp ?? null
    );
  },
  failure: "load the completion time",
});

export function TicketClosingLine() {
  const { record: ticket } = useOpenTicket();
  const now = useNow();
  const closed = externalSource(ticket)?.closed_at;
  const timestamp = useRead(doneTime, closed ? skip : ticket.reference);
  const evidence = useOpenTicket("evidence");
  const time = closed ?? timestamp.value;
  const pr = evidence.value?.proof.find((item) => item.kind === "pull_request");
  const number =
    pr?.value.match(
      /\/(?:pull|pull-requests|merge_requests)\/(\d+)(?:[/?#]|$)/,
    )?.[1] ??
    pr?.name.match(/#(\d+)\b/)?.[1] ??
    pr?.value.match(/^#?(\d+)$/)?.[1];
  return (
    <p className="ticket-closing-line text-muted-foreground">
      <Check className="size-4" aria-hidden="true" />
      <span>
        Done
        {time && (
          <>
            {" "}
            <Tooltip content={formatDateTime(time)}>
              <time dateTime={time}>{relativeDateTime(time, now)}</time>
            </Tooltip>
          </>
        )}
      </span>
      {pr && (
        <>
          <span aria-hidden="true">·</span>
          <SourceLink url={pr.value}>
            {number ? `PR ${number}` : pr.name}
          </SourceLink>
        </>
      )}
    </p>
  );
}
