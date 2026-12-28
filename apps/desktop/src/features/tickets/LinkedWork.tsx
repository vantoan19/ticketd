import {
  use,
  useEffect,
  useId,
  useImperativeHandle,
  useLayoutEffect,
  useState,
  type ReactNode,
  type Ref,
} from "react";
import { statusWord } from "@/lib/statuses";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { createPortal } from "react-dom";
import { Progress } from "@/components/ui/progress";
import { MoreHorizontal, Unlink, X } from "@/lib/icons";
import {
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
} from "@/components/ui/context-menu";
import { useCopyText } from "@/components/ui/use-copy-text";
import { Button } from "@/components/ui/button";
import { Disclosure } from "@/components/ui/disclosure";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { RecordLink } from "@/components/ui/record-link";
import { Reference } from "@/components/ui/reference";
import { SectionHeader } from "@/components/ui/section-header";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Skeleton } from "@/components/ui/skeleton";
import { SourceLink } from "@/features/tickets/SourceLink";
import { ConfirmPopover } from "@/components/ui/confirm-popover";
import { Duplicates } from "@/features/tickets/Duplicates";
import { LinkTicketDialog } from "@/features/tickets/LinkTicketDialog";
import type { DuplicateTarget } from "@/lib/api/client";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { ofTotal } from "@/lib/format";
import {
  isDuplicateKind,
  linkLabel,
  type LinkKind,
  type LinkRow,
} from "./linked-work";
import { useLinkedGroup } from "./linked-group";
import { Backlinks, type MentionTarget } from "./Backlinks";
import { useOpenTicket } from "./open-ticket";
import {
  duplicateTargetParts,
  externalDuplicateTarget,
  externalSource,
} from "@/features/tickets/ticket-source";
import { RailPlacement } from "@/features/tickets/rail-placement";
import { TicketRailToggle } from "./RailSection";
import { ReferenceRow } from "@/features/tickets/ReferenceRow";
import { Presence } from "@/components/ui/motion";
import { orderBlockers, type LinkedWorkState } from "./useLinkedWork";
import { scrollDetailToElement } from "./detail-scroll";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";
import "./linked-work.css";

/** The dialogs the relationship actions open; one instance serves the rail and Subtickets. */
export function LinkedWorkDialogs({
  work,
  linkFallback,
}: {
  work: LinkedWorkState;
  linkFallback?: (opener: HTMLButtonElement) => HTMLButtonElement | null;
}) {
  const { ticket, changed } = work;
  return (
    <>
      <LinkTicketDialog
        ticket={ticket}
        open={work.linking !== null}
        {...(work.linking && { initialKind: work.linking })}
        resolveReturnFocus={() => {
          const opener = work.linkOpener.current;
          return (
            opener &&
            (opener.isConnected ? opener : (linkFallback?.(opener) ?? null))
          );
        }}
        onOpenChange={(open) => {
          if (!open) work.closeLink();
        }}
        onLinked={() => changed()}
      />
      {ticket.duplicate_redirect && work.redirecting && (
        <Duplicates
          ticket={ticket}
          initialCanonical={ticket.duplicate_redirect}
          refresh={() => changed()}
          open
          onOpenChange={work.setRedirecting}
          title="Point this duplicate at the original"
          description={`${ticket.duplicate_of} became a duplicate of ${ticket.duplicate_redirect}. Review the dependencies, then mark ${ticket.reference} as a duplicate of ${ticket.duplicate_redirect} instead.`}
        />
      )}
      {work.reviewing && (
        <Duplicates
          ticket={ticket}
          startSeparate
          refresh={() => changed()}
          open
          onOpenChange={work.setReviewing}
          title="Review dependencies"
          description={`Move dependencies between ${ticket.reference} and another ticket.`}
        />
      )}
    </>
  );
}

const relatedKinds: LinkKind[] = ["related", "discovered_while", "discoveries"];
const openLimit = 7;
const activeStatuses = ["In review", "In progress", "Todo"];

function BlockingSubticketActions({
  row,
  blocker,
  disabled,
  onRemove,
}: {
  row: LinkRow;
  blocker: LinkRow;
  disabled: boolean;
  onRemove: (row: LinkRow) => void;
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton
          size="icon-xs"
          label={`Actions for linked ${row.reference}`}
        >
          <MoreHorizontal aria-hidden="true" />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuGroup>
          <DropdownMenuItem
            variant="destructive"
            disabled={disabled}
            onSelect={() => onRemove(row)}
          >
            <Unlink aria-hidden="true" />
            Remove subticket
          </DropdownMenuItem>
          <DropdownMenuItem
            variant="destructive"
            disabled={disabled}
            onSelect={() => onRemove(blocker)}
          >
            <Unlink aria-hidden="true" />
            Remove blocker
          </DropdownMenuItem>
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** What a linked ticket's right-click menu says removing it is called. */
const removeLabel = (kind: string) =>
  kind === "subticket"
    ? "Remove subticket"
    : kind === "blocked_by"
      ? "Remove blocker"
      : `Remove from ${linkLabel(kind as LinkKind)}`;

/** A linked ticket's menu: Open, Copy reference, then the removal (its Undo is on the status line). */
function LinkedRowRows({
  row,
  blocker,
  removable,
  onOpen,
  onRemove,
}: {
  row: LinkRow;
  blocker: LinkRow | undefined;
  removable: boolean;
  onOpen: () => void;
  onRemove: (row: LinkRow) => void;
}) {
  const copy = useCopyText();
  return (
    <>
      <ContextMenuItem onSelect={onOpen}>
        <DesktopIcon name="ArrowUpRight" size={14} />
        Open
        <ContextMenuShortcut>↵</ContextMenuShortcut>
      </ContextMenuItem>
      <ContextMenuItem onSelect={() => copy("reference", row.reference)}>
        <DesktopIcon name="Copy" size={14} />
        Copy reference
      </ContextMenuItem>
      {removable && (
        <>
          <ContextMenuSeparator />
          <ContextMenuItem variant="destructive" onSelect={() => onRemove(row)}>
            <DesktopIcon name="Unlink" size={14} />
            {removeLabel(row.kind)}
          </ContextMenuItem>
          {blocker && (
            <ContextMenuItem
              variant="destructive"
              onSelect={() => onRemove(blocker)}
            >
              <DesktopIcon name="Unlink" size={14} />
              Remove blocker
            </ContextMenuItem>
          )}
        </>
      )}
    </>
  );
}

export type LinkedWorkRowFocus = {
  kind: string;
  reference: string;
  action: boolean;
};

export type LinkedWorkHandle = {
  openSubtickets(): void;
  restoreRowFocus(focus: LinkedWorkRowFocus, page: HTMLElement): void;
};

export function LinkedWork({
  work,
  select,
  onMention,
  railLead,
  subticketSection,
  inlineSubtickets = false,
  ref,
}: {
  work: LinkedWorkState;
  select: (reference: string, options?: RecordClickOptions) => void;
  onMention: (target: MentionTarget) => void;
  railLead?: (subtickets: ReactNode) => ReactNode;
  subticketSection?: HTMLElement | null;
  inlineSubtickets?: boolean;
  ref?: Ref<LinkedWorkHandle>;
}) {
  const { ticket, reference, current, pending } = work;
  const titleId = useId();
  const linksId = useId();
  const [linksOpen, setLinksOpen] = useState(true);
  const mentions = useOpenTicket("backlinks");
  const documentLinks = useOpenTicket("documentBacklinks");
  const placement = use(RailPlacement);
  const density = placement === "column" ? "list" : "rail";
  const rail = railLead !== undefined;
  const separateSubtickets = rail || inlineSubtickets;
  const readOnly = ticket.trashed;
  const links = current?.links;
  const related = work.rows.filter((row) => relatedKinds.includes(row.kind));
  const subtickets = work.rows.filter((row) => row.kind === "subticket");
  const subticketReferences = new Set(subtickets.map((row) => row.reference));
  const blockersByReference = new Map(
    work.rows
      .filter((row) => row.kind === "blocked_by")
      .map((row) => [row.reference, row]),
  );
  const blockers = [...blockersByReference.values()].filter(
    (row) => !subticketReferences.has(row.reference),
  );
  const blocking = work.rows.filter((row) => row.kind === "blocks");
  const parent = work.rows.filter((row) => row.kind === "parent");
  const duplicates = work.rows.filter((row) => isDuplicateKind(row.kind));
  const allBlockers = links
    ? orderBlockers(work).filter(
        (row) => !subticketReferences.has(row.reference),
      )
    : [];
  const subticketPartial = links?.children.next_offset != null;
  const total = subticketPartial
    ? (links?.children_progress.total ?? 0)
    : subtickets.length;
  const done = subticketPartial
    ? (links?.children_progress.done ?? 0)
    : subtickets.filter((row) => row.status === "Done").length;
  const groups = [
    {
      kind: "blocked_by",
      label: "Blocked by",
      rows: blockers,
      total: allBlockers.length,
      openTotal: allBlockers.filter((row) => row.unresolved).length,
      partial: links?.prerequisites.next_offset != null,
    },
    {
      kind: "subticket",
      label: "Subtickets",
      rows: subtickets,
      total,
      partial: subticketPartial,
      doneTotal: done,
    },
    {
      kind: "blocks",
      label: "Blocks",
      rows: blocking,
      total: blocking.length,
      partial: links?.blocking.next_offset != null,
    },
    {
      kind: "related",
      label: "Related",
      rows: related,
      total: related.length,
      partial: [
        links?.related,
        links?.discovered_while,
        links?.discoveries,
      ].some((page) => page?.next_offset != null),
    },
  ] as const;
  const [blockersOpen, setBlockersOpen] = useLinkedGroup(
    ticket.id,
    "blocked_by",
    groups[0].openTotal > 0,
  );
  const [subticketsOpen, setSubticketsOpen] = useLinkedGroup(
    ticket.id,
    "subticket",
    !rail && subtickets.some(isOpen),
  );
  const subticketFilter = useLinkedGroup(
    ticket.id,
    "show-all-subtickets",
    false,
  );
  const [parentOpen, setParentOpen] = useLinkedGroup(
    ticket.id,
    "parent",
    false,
  );
  const [blockingOpen, setBlockingOpen] = useLinkedGroup(
    ticket.id,
    "blocks",
    blocking.some(isOpen),
  );
  const [relatedOpen, setRelatedOpen] = useLinkedGroup(
    ticket.id,
    "related",
    !rail && related.some(isOpen),
  );
  const [duplicateOfOpen, setDuplicateOfOpen] = useLinkedGroup(
    ticket.id,
    "duplicate_of",
    true,
  );
  const [duplicatesOpen, setDuplicatesOpen] = useLinkedGroup(
    ticket.id,
    "duplicates",
    false,
  );
  const disclosures = [
    [blockersOpen, setBlockersOpen],
    [subticketsOpen, setSubticketsOpen],
    [blockingOpen, setBlockingOpen],
    [relatedOpen, setRelatedOpen],
  ] as const;
  const [focusRestore, setFocusRestore] = useState<{
    focus: LinkedWorkRowFocus;
    page: HTMLElement;
  } | null>(null);
  useImperativeHandle(ref, () => ({
    openSubtickets: () => setSubticketsOpen(true),
    restoreRowFocus(focus, page) {
      setLinksOpen(true);
      if (focus.kind === "parent") setParentOpen(true, false);
      const group = groups.findIndex(({ rows }) =>
        rows.some(
          ({ kind, reference }) =>
            kind === focus.kind && reference === focus.reference,
        ),
      );
      disclosures[group]?.[1](true, false);
      setFocusRestore({ focus, page });
    },
  }));
  useLayoutEffect(() => {
    if (!focusRestore || document.activeElement !== document.body) return;
    const { focus, page } = focusRestore;
    const row = [...page.querySelectorAll<HTMLElement>(".reference-row")].find(
      ({ dataset }) =>
        dataset.kind === focus.kind && dataset.reference === focus.reference,
    );
    const action =
      focus.action &&
      row?.querySelector<HTMLElement>(
        ".reference-row-action button:not(:disabled)",
      );
    const target = row?.querySelector<HTMLElement>(".reference-row-title");
    if (target && !target.closest("[hidden], [inert]")) {
      target.focus();
      if (action) action.focus();
    } else if (focus.kind === "parent")
      page
        .querySelector<HTMLElement>(".ticket-parent-line [role=link]")
        ?.focus();
    else if (focus.kind === "blocked_by")
      page.querySelector<HTMLElement>("[data-linked-work-blockers]")?.focus();
  }, [focusRestore, subticketSection]);

  const { loadingMore, moreFailure, showMore } = work;
  const pagingInlineSubtickets =
    (inlineSubtickets || (rail && subticketSection != null)) &&
    subticketPartial;
  const needsPage =
    pagingInlineSubtickets ||
    groups.some(
      (group, index) =>
        (!rail || group.kind !== "blocked_by") &&
        group.partial &&
        (disclosures[index]?.[0] ||
          (group.kind !== "blocked_by" &&
            (group.kind !== "subticket" || group.total !== group.doneTotal) &&
            !group.rows.some(isOpen))),
    ) ||
    links?.duplicates.next_offset != null;
  useEffect(() => {
    if (needsPage && !loadingMore && !moreFailure) showMore();
  }, [needsPage, loadingMore, moreFailure, showMore, links]);

  const external = externalDuplicateTarget(ticket);
  const isGitHubOwned = externalSource(ticket)?.provider === "github";
  const order = work.rows.map((row) => `${row.kind}-${row.reference}`).join();
  function renderRow(row: LinkRow, rowDensity: "list" | "rail" = density) {
    const blocker =
      row.kind === "subticket"
        ? blockersByReference.get(row.reference)
        : undefined;
    const caption = blocker
      ? `${statusText(row)} · blocks this`
      : statusText(row);
    const actionSize = rowDensity === "rail" ? "icon-row-action" : "icon-xs";
    return (
      <ReferenceRow
        key={`${row.kind}-${row.reference}`}
        kind={row.kind}
        animated
        layoutDependency={order}
        density={rowDensity}
        reference={row.reference}
        title={row.title}
        status={row.status}
        own={row.project_status}
        statusLabel={statusText(row)}
        caption={caption}
        onOpen={(event) => {
          if (isPromoteClick(event)) {
            select(row.reference, { promote: true });
          } else {
            select(row.reference);
          }
        }}
        menu={{
          label: `${row.reference} actions`,
          rows: () => (
            <LinkedRowRows
              row={row}
              blocker={blocker}
              removable={!readOnly && !isDuplicateKind(row.kind) && !pending}
              onOpen={() => select(row.reference)}
              onRemove={(link) => void work.remove(link)}
            />
          ),
        }}
        action={
          readOnly ? undefined : isDuplicateKind(row.kind) ? (
            externalSource(work.ticket)?.status_locked ? undefined : (
              <RemoveDuplicate
                row={row}
                ticket={reference}
                size={actionSize}
                disabled={pending}
                onRemove={() => work.remove(row)}
              />
            )
          ) : blocker ? (
            <BlockingSubticketActions
              row={row}
              blocker={blocker}
              disabled={pending}
              onRemove={(link) => void work.remove(link)}
            />
          ) : (
            <IconButton
              label={`Remove ${row.reference} from ${linkLabel(row.kind)}`}
              size={actionSize}
              tooltipSide="top"
              disabled={pending}
              onClick={() => void work.remove(row)}
            >
              <X aria-hidden="true" />
            </IconButton>
          )
        }
      />
    );
  }
  const hasRelationships =
    !current ||
    current.failure ||
    work.error ||
    external ||
    duplicates.length > 0 ||
    (rail && parent.length > 0) ||
    groups.some(
      (group) =>
        (!rail || group.kind !== "blocked_by") &&
        (!separateSubtickets || group.kind !== "subticket") &&
        (group.total > 0 || group.partial),
    );
  const hasSubtickets = total > 0 || subticketPartial;
  const subticketNote = isGitHubOwned
    ? "Subtickets stay local; publishing never includes them."
    : undefined;
  const railBeforeLinked = railLead?.(
    hasSubtickets ? (
      <Button
        type="button"
        variant="ghost"
        size="compact"
        data-ticket-rail-subtickets
        aria-label={`Subtickets ${ofTotal(done, total)}`}
        onClick={() => {
          setSubticketsOpen(true);
          const heading = subticketSection?.querySelector<HTMLElement>("h2");
          const scroller = heading?.closest<HTMLElement>(".detail-scroll");
          heading?.focus({ preventScroll: true });
          if (scroller && heading) scrollDetailToElement(scroller, heading, 24);
        }}
      >
        <svg
          className="ticket-subtickets-ring"
          viewBox="0 0 16 16"
          aria-hidden="true"
        >
          <circle
            cx="8"
            cy="8"
            r="6"
            stroke="currentColor"
            strokeOpacity="0.2"
          />
          <circle
            cx="8"
            cy="8"
            r="6"
            stroke="currentColor"
            pathLength="1"
            strokeDasharray={`${total > 0 ? done / total : 0} 1`}
            transform="rotate(-90 8 8)"
          />
        </svg>
        <span aria-hidden="true">{ofTotal(done, total)}</span>
        <DesktopIcon name="ChevronRight" size={14} data-icon="inline-end" />
      </Button>
    ) : null,
  );
  const railLinkedTotal = rail
    ? parent.length +
      blocking.length +
      related.length +
      duplicates.length +
      (mentions.value?.total ?? 0) +
      (documentLinks.value?.total ?? 0)
    : 0;
  const pagingStatus = (
    <>
      {loadingMore && (
        <span className="linked-work-note" role="status">
          Loading more relationships…
        </span>
      )}
      {moreFailure && (
        <FailureState
          size="inline"
          failure={moreFailure}
          onRetry={work.retry}
        />
      )}
    </>
  );
  const linkedSection = (
    <section
      className="linked-work"
      id={`linked-work-${reference}`}
      aria-labelledby={titleId}
    >
      <SectionHeader
        title={
          rail ? (
            <TicketRailToggle
              controls={linksId}
              expanded={linksOpen}
              onToggle={() => setLinksOpen((open) => !open)}
            >
              Linked
              {railLinkedTotal > 0 && (
                <span className="ticket-rail-count" aria-hidden="true">
                  {" "}
                  ({railLinkedTotal})
                </span>
              )}
            </TicketRailToggle>
          ) : (
            "Linked"
          )
        }
        titleId={titleId}
        level={2}
        variant={inlineSubtickets ? "compact" : undefined}
        actions={
          rail && !readOnly ? (
            <IconButton
              size="icon-row-action"
              label="Link ticket"
              disabled={pending}
              onClick={(event) => work.openLink("related", event.currentTarget)}
            >
              <DesktopIcon name="Plus" />
            </IconButton>
          ) : undefined
        }
      >
        {!separateSubtickets && total > 0 && (
          <div className="linked-work-progress">
            <Progress
              aria-label="Subticket progress"
              value={done}
              max={total}
            />
            <span className="linked-work-note">
              {done === total
                ? `All ${total} done`
                : `${done} of ${total} done`}
            </span>
          </div>
        )}
      </SectionHeader>
      <div
        id={linksId}
        className="linked-work-body"
        hidden={rail && !linksOpen}
      >
        {!current && (
          <div
            className="linked-work-loading"
            role="status"
            aria-label="Loading relationships"
          >
            <Skeleton shape="circle" className="size-4" />
            <Skeleton className="h-3 w-11" />
            <Skeleton className="h-3 flex-1" />
          </div>
        )}
        {current?.failure && (
          <FailureState
            size="inline"
            failure={current.failure}
            onRetry={work.retry}
          />
        )}
        {rail && parent.length > 0 && (
          <RelationshipGroup
            kind="parent"
            label="Parent"
            rows={parent}
            total={parent.length}
            partial={false}
            triggerLabel="Parent"
            open={parentOpen}
            onOpenChange={setParentOpen}
            renderRow={renderRow}
            focusRestore={focusRestore?.focus}
          />
        )}
        {groups.map((group, index) => {
          const disclosure = disclosures[index];
          if (
            !disclosure ||
            (group.total === 0 && !group.partial) ||
            (rail && group.kind === "blocked_by") ||
            (separateSubtickets && group.kind === "subticket")
          )
            return null;
          const [open, setOpen] = disclosure;
          return (
            <RelationshipGroup
              key={group.kind}
              {...group}
              open={open}
              onOpenChange={setOpen}
              renderRow={renderRow}
              focusRestore={focusRestore?.focus}
              note={group.kind === "subticket" ? subticketNote : undefined}
              filter={group.kind === "subticket" ? subticketFilter : undefined}
            />
          );
        })}
        <Backlinks
          mentions={mentions}
          documentLinks={documentLinks}
          select={onMention}
          rail={rail}
        />
        {(["duplicate_of", "duplicates"] as const).map((kind) => {
          const rows = duplicates.filter((row) => row.kind === kind);
          if (rows.length === 0) return null;
          const isDuplicateOf = kind === "duplicate_of";
          return (
            <section
              aria-label={linkLabel(kind)}
              className="linked-work-disclosure"
              key={kind}
            >
              <Disclosure
                {...(density === "rail" && { iconSize: 12 as const })}
                label={linkLabel(kind)}
                count={rows.length}
                open={isDuplicateOf ? duplicateOfOpen : duplicatesOpen}
                onOpenChange={
                  isDuplicateOf ? setDuplicateOfOpen : setDuplicatesOpen
                }
              >
                <ul className="reference-rows">
                  <Presence initial={false} mode="popLayout">
                    {rows.map((row) => renderRow(row))}
                  </Presence>
                </ul>
              </Disclosure>
            </section>
          );
        })}
        {external && <ExternalTarget target={external} select={select} />}
        {!readOnly && ticket.duplicate_redirect && (
          <p className="linked-work-note">
            {ticket.duplicate_of} is itself a duplicate of{" "}
            {ticket.duplicate_redirect}.{" "}
            <Button
              variant="link"
              size="inline"
              onClick={() => work.setRedirecting(true)}
            >
              Point this at {ticket.duplicate_redirect}
            </Button>
          </p>
        )}
        {!pagingInlineSubtickets && pagingStatus}
        {work.error && <FailureAlert size="compact" failure={work.error} />}
      </div>
    </section>
  );
  const showLinked =
    hasRelationships ||
    mentions.value?.total ||
    mentions.failure ||
    documentLinks.value?.total ||
    documentLinks.failure;
  const subticketsBlock = separateSubtickets && hasSubtickets && (
    <section className="subtickets" aria-label="Subtickets">
      <RelationshipGroup
        {...groups[1]}
        inline
        inlineAction={
          !readOnly && (
            <Button
              type="button"
              variant="ghost"
              size="quiet"
              aria-label="Add subticket"
              data-add-subticket=""
              disabled={pending}
              onClick={(event) =>
                work.openLink("subticket", event.currentTarget)
              }
            >
              <DesktopIcon name="Plus" size={14} />
              Add
            </Button>
          )
        }
        open={subticketsOpen}
        onOpenChange={setSubticketsOpen}
        renderRow={(row) => renderRow(row, "list")}
        focusRestore={focusRestore?.focus}
        note={subticketNote}
        filter={subticketFilter}
      />
      {pagingInlineSubtickets && pagingStatus}
    </section>
  );
  return (
    <>
      {railBeforeLinked}
      {!rail && subticketsBlock}
      {showLinked ? linkedSection : null}
      {rail &&
        subticketSection &&
        createPortal(subticketsBlock, subticketSection)}
    </>
  );
}

function isOpen(row: LinkRow) {
  return row.kind === "blocked_by"
    ? row.unresolved
    : activeStatuses.includes(row.status);
}

function RelationshipGroup({
  kind,
  label,
  triggerLabel,
  rows,
  partial,
  total,
  openTotal,
  doneTotal,
  open,
  onOpenChange,
  renderRow,
  note,
  focusRestore,
  inline = false,
  inlineAction,
  filter,
}: {
  kind: string;
  label: string;
  triggerLabel?: ReactNode;
  rows: LinkRow[];
  partial: boolean;
  total: number;
  openTotal?: number | undefined;
  doneTotal?: number;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  renderRow: (row: LinkRow) => ReactNode;
  note?: string | undefined;
  focusRestore?: LinkedWorkRowFocus | undefined;
  inline?: boolean;
  inlineAction?: ReactNode;
  filter?: ReturnType<typeof useLinkedGroup> | undefined;
}) {
  const rail = use(RailPlacement) !== "column";
  const active = (row: LinkRow) => kind === "parent" || isOpen(row);
  const openRows = rows.filter(active).sort((a, b) => {
    const rank = (status: string) => {
      const index = activeStatuses.indexOf(status);
      return index === -1 ? activeStatuses.length : index;
    };
    return rank(a.status) - rank(b.status);
  });
  const doneRows = rows.filter((row) => !active(row) && row.status === "Done");
  const otherFinished = rows.filter(
    (row) => !active(row) && row.status !== "Done",
  );
  const openCount = openTotal ?? openRows.length;
  const doneCount = doneTotal ?? doneRows.length;
  const review = openRows.filter((row) => row.status === "In review").length;
  const progress = openRows.filter(
    (row) => row.status === "In progress",
  ).length;
  let summary = openCount > 0 ? `${openCount} open` : "all finished";
  if (kind === "subticket") {
    if (total === doneCount && openCount === 0) summary = "all done";
    else if (review > 0) summary = `${review} in review`;
    else if (progress > 0) summary = `${progress} in progress`;
    else if (partial)
      summary = openCount > 0 ? `${openCount} open loaded` : "loading links";
  }
  const unknownTotal = partial && kind !== "subticket" && kind !== "blocked_by";
  if (unknownTotal && !openCount) summary = "loading links";
  const showSubticketControls = kind === "subticket" && total > 5;
  const hasSubticketFilter = showSubticketControls && openRows.length > 0;
  const showAll = !hasSubticketFilter || filter?.[0];
  const progressBar = showSubticketControls && (
    <Progress aria-label="Subticket completion" value={doneCount} max={total} />
  );
  const filterActions = hasSubticketFilter && filter && (
    <SegmentedControl
      aria-label="Filter subtickets"
      variant="section"
      value={showAll ? "all" : "open"}
      onValueChange={(value) => filter[1](value === "all")}
      options={[
        { value: "open", label: partial ? "Open" : `Open ${openCount}` },
        { value: "all", label: `All ${total}` },
      ]}
    />
  );
  const content = (
    <>
      {note && <p className="linked-work-note">{note}</p>}
      {!inline && showSubticketControls && (
        <div className="linked-work-subtickets-controls">
          <div className="linked-work-subtickets-progress">
            {progressBar}
            <span className="linked-work-note">
              {doneCount} / {total}
            </span>
          </div>
          {filterActions}
        </div>
      )}
      <ul className="reference-rows">
        <Presence initial={false} mode="popLayout">
          {openRows.slice(0, openLimit).map((row) => renderRow(row))}
        </Presence>
      </ul>
      <RelationshipFold
        label="more open"
        count={Math.max(0, openCount - openLimit)}
        rows={openRows.slice(openLimit)}
        renderRow={renderRow}
        focusRestore={focusRestore}
      />
      {showAll && (
        <>
          <RelationshipFold
            label="done"
            count={doneCount}
            rows={doneRows}
            renderRow={renderRow}
            focusRestore={focusRestore}
          />
          <RelationshipFold
            label="finished"
            count={otherFinished.length}
            rows={otherFinished}
            renderRow={renderRow}
            focusRestore={focusRestore}
          />
        </>
      )}
    </>
  );
  return (
    <div className="linked-work-disclosure">
      {inline ? (
        <>
          <SectionHeader
            title={label}
            level={2}
            count={`${doneCount} / ${total}`}
            variant="compact"
            focusTarget
            actions={
              (filterActions || inlineAction) && (
                <>
                  {filterActions}
                  {inlineAction}
                </>
              )
            }
          >
            {progressBar}
          </SectionHeader>
          {content}
        </>
      ) : (
        <Disclosure
          {...(rail && { iconSize: 12 as const })}
          label={
            triggerLabel ?? (
              <>
                {label} <span className="linked-work-note">{summary}</span>
              </>
            )
          }
          {...(!triggerLabel && { count: unknownTotal ? `${total}+` : total })}
          open={open}
          onOpenChange={onOpenChange}
        >
          {content}
        </Disclosure>
      )}
    </div>
  );
}

function RelationshipFold({
  label,
  count,
  rows,
  renderRow,
  focusRestore,
}: {
  label: string;
  count: number;
  rows: LinkRow[];
  renderRow: (row: LinkRow) => ReactNode;
  focusRestore: LinkedWorkRowFocus | undefined;
}) {
  const rail = use(RailPlacement) !== "column";
  if (count === 0) return null;
  const preview = rows.slice(0, 2).map((row) => row.reference);
  const name = [`${count} ${label}`, preview.join(", ")]
    .filter(Boolean)
    .join(": ");
  const restoreOpen = rows.some(
    ({ kind, reference }) =>
      kind === focusRestore?.kind && reference === focusRestore.reference,
  );
  return (
    <div className="linked-work-fold">
      <Disclosure
        {...(rail && { iconSize: 12 as const })}
        key={String(restoreOpen)}
        defaultOpen={restoreOpen}
        label={`${name}${preview.length > 0 && count > preview.length ? ` +${count - preview.length}` : ""}`}
      >
        <ul className="reference-rows">
          <Presence initial={false} mode="popLayout">
            {rows.map((row) => renderRow(row))}
          </Presence>
        </ul>
      </Disclosure>
    </div>
  );
}

/** The canonical issue a source named for a duplicate, without pretending it is a local ticket. */
function ExternalTarget({
  target,
  select,
}: {
  target: DuplicateTarget;
  select: (reference: string, options?: RecordClickOptions) => void;
}) {
  const { label, ticket, note, url } = duplicateTargetParts(target);
  return (
    <section aria-label={linkLabel("duplicate_of")}>
      <div className="linked-work-group">
        <span>{linkLabel("duplicate_of")}</span>
      </div>
      <p className="linked-work-external">
        {ticket ? (
          <RecordLink
            onClick={(event) => {
              if (isPromoteClick(event)) {
                select(ticket, { promote: true });
              } else {
                select(ticket);
              }
            }}
          >
            {label}
          </RecordLink>
        ) : url ? (
          <SourceLink url={url}>{label}</SourceLink>
        ) : // A reference is monospace; "Unknown" is a word.
        target.kind === "unknown" ? (
          <span>{label}</span>
        ) : (
          <Reference>{label}</Reference>
        )}{" "}
        <span className="linked-work-note">{note}</span>
      </p>
    </section>
  );
}

/**
 * Removing a duplicate link is not a plain delete: it restores the duplicate's
 * earlier status and leaves moved dependencies where they are. A small confirm
 * says so; after it, the status line offers Review dependencies.
 */
function RemoveDuplicate({
  row,
  ticket,
  size,
  disabled,
  onRemove,
}: {
  row: LinkRow;
  ticket: string;
  size: "icon-row-action" | "icon-xs";
  disabled: boolean;
  onRemove: () => Promise<FailureDescription | null | undefined>;
}) {
  const [open, setOpen] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const duplicate = row.kind === "duplicate_of" ? ticket : row.reference;
  const canonical = row.kind === "duplicate_of" ? row.reference : ticket;
  return (
    <ConfirmPopover
      open={open}
      onOpenChange={(next) => {
        if (next) setFailure(null);
        setOpen(next);
      }}
      trigger={
        <IconButton
          label={`Remove ${row.reference} from ${linkLabel(row.kind)}`}
          size={size}
          tooltipSide="top"
          disabled={disabled}
        >
          <X aria-hidden="true" />
        </IconButton>
      }
      title="Remove the duplicate link?"
      description={`${duplicate} returns to the status it had before. Dependencies moved to ${canonical} stay there.`}
      icon={<Unlink />}
      confirmLabel="Remove duplicate link"
      confirmVariant="destructive"
      busy={disabled}
      error={failure}
      onConfirm={() => {
        void onRemove().then((result) => {
          if (result === null) setOpen(false);
          else {
            setFailure(
              result ?? {
                code: "failed",
                title: "Couldn't remove the duplicate link",
                sentence: "Give the previous removal a moment, then try again.",
                action: "retry",
                details: "",
              },
            );
          }
        });
      }}
    />
  );
}

function statusText(row: LinkRow) {
  const parts: string[] = [statusWord(row)];
  if (row.kind === "blocked_by" && row.unresolved) parts.push("not done");
  if (row.trashed) parts.push("in Trash");
  if (row.kind === "discovered_while" || row.kind === "discoveries")
    parts.push(linkLabel(row.kind));
  return parts.join(" · ");
}
