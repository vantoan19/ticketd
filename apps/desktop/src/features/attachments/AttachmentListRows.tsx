import { memo, useId, useLayoutEffect, useRef, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Count } from "@/components/ui/count";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Item } from "@/components/ui/item";
import { Reference } from "@/components/ui/reference";
import { SearchHighlight } from "@/components/ui/search-highlight";
import { Tooltip } from "@/components/ui/tooltip";
import {
  sameRowProps,
  type GroupedListItemProps,
  type useGroupFolds,
} from "@/components/ui/use-grouped-list";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { AttachmentBrowseRow } from "@/lib/api/attachments";
import type { ThumbnailAvailability } from "@/features/sync-review/availability";
import { formatDateTime, listTime, startOfLocalDay } from "@/lib/format";
import { ariaKeyShortcuts, matchesShortcut } from "@/lib/shortcuts";
import { useSteady } from "@/lib/steady";
import { FileUnreadDot } from "./AttachmentRow";
import { AttachmentThumbnail } from "./AttachmentThumbnail";
import { applyAttachmentOpens } from "./attachment-opens";
import { FilesListLoading } from "./FilesListLoading";
import { fitName } from "./file-name";
import { useFilenameMeasure } from "./use-filename-measure";
import { useAttachmentContactSheet } from "./file-reads";
import {
  attachmentStackIds,
  attachmentStackThumbnails,
  type AttachmentListEntry,
  type AttachmentStack,
} from "./attachment-list-entries";

type ThumbnailStorage = (id: string) => ThumbnailAvailability;

type StackMembersChanged = (stack: string, members?: readonly string[]) => void;

export function AttachmentListRows({
  entries,
  label,
  folds,
  item,
  renderRow,
  thumbnailStorage,
  onSelectStack,
  selectedStackId,
  query = "",
  openedHere,
  defer = false,
  onStackSettled,
  onStackMembers,
}: {
  entries: readonly AttachmentListEntry[];
  label: string;
  folds: ReturnType<typeof useGroupFolds>;
  item: (id: string) => GroupedListItemProps;
  renderRow: (
    row: AttachmentBrowseRow,
    homeInSet?: boolean,
    stack?: AttachmentStack,
  ) => ReactNode;
  thumbnailStorage: ThumbnailStorage;
  onSelectStack?: (stack: AttachmentStack) => void;
  selectedStackId?: string | undefined;
  query?: string;
  openedHere?: ReadonlyMap<string, string>;
  defer?: boolean;
  onStackSettled?: () => void;
  onStackMembers?: StackMembersChanged;
}) {
  const setOpen = useSteady(folds.setOpen);
  const select = useSteady((stack: AttachmentStack) => onSelectStack?.(stack));
  const settle = useSteady(() => onStackSettled?.());
  const today = startOfLocalDay(new Date());
  return (
    <ul className="attachment-rows" aria-label={label}>
      {entries.map((entry) => {
        if (!("id" in entry)) return renderRow(entry);
        const open = folds.isOpen(entry.id, false);
        return (
          <AttachmentStackRow
            key={entry.id}
            stack={entry}
            open={open}
            selected={selectedStackId === entry.id}
            onOpenChange={setOpen}
            roving={item(entry.id)}
            // Only an open stack draws its Files.
            renderRow={open ? renderRow : undefined}
            thumbnailStorage={thumbnailStorage}
            onSelect={select}
            query={query}
            openedHere={open ? openedHere : undefined}
            defer={open && defer}
            onStackSettled={settle}
            onStackMembers={onStackMembers}
            today={today}
          />
        );
      })}
    </ul>
  );
}

type StackRowProps = {
  stack: AttachmentStack;
  open: boolean;
  selected: boolean;
  onOpenChange: (id: string, open: boolean) => void;
  roving: GroupedListItemProps;
  renderRow:
    | ((
        row: AttachmentBrowseRow,
        homeInSet?: boolean,
        stack?: AttachmentStack,
      ) => ReactNode)
    | undefined;
  thumbnailStorage: ThumbnailStorage;
  onSelect: (stack: AttachmentStack) => void;
  query: string;
  openedHere: ReadonlyMap<string, string> | undefined;
  defer: boolean;
  onStackSettled: () => void;
  onStackMembers: StackMembersChanged | undefined;
  /** Its time reads differently tomorrow. */
  today: number;
};

/** Draws again only when something it shows changed; for its stills that is their storage answer. */
const AttachmentStackRow = memo(
  StackRow,
  (before, after) =>
    sameRowProps(
      { ...before, thumbnailStorage: after.thumbnailStorage },
      after,
    ) &&
    attachmentStackThumbnails(after.stack).every(
      ({ attachment: { id } }) =>
        before.thumbnailStorage(id) === after.thumbnailStorage(id),
    ),
);

function StackRow({
  stack,
  open,
  selected,
  onOpenChange,
  roving,
  renderRow,
  thumbnailStorage,
  onSelect,
  query,
  openedHere,
  defer,
  onStackSettled,
  onStackMembers,
}: StackRowProps) {
  const main = useRef<HTMLButtonElement>(null);
  const listId = useId();
  const captionId = useId();
  const { source, compact } = stack;
  const unread = compact
    ? compact.unread
    : stack.files.some((file) => !file.opened);
  const size = compact ? compact.members.length : stack.files.length;
  const count = `${size} ${size === 1 ? "file" : "files"}`;
  const reference =
    source.kind === "ticket"
      ? source.reference
      : source.kind === "document" && source.spec
        ? "Spec"
        : null;
  const renderMember = (row: AttachmentBrowseRow) =>
    renderRow?.(
      row,
      source.kind === row.home?.kind && source.id === row.home.id,
      stack,
    );
  return (
    <li>
      <Item asChild variant="navigator">
        <div
          className="attachment-stack-header"
          data-expanded={open || undefined}
          data-open={selected || undefined}
        >
          <button
            type="button"
            ref={main}
            data-slot="attachment-row"
            data-id={stack.id}
            className="attachment-mrow-main"
            {...roving}
            aria-expanded={open}
            aria-current={selected || undefined}
            aria-controls={open ? listId : undefined}
            aria-label={`${source.title}, ${count}`}
            aria-describedby={captionId}
            aria-keyshortcuts={`${roving["aria-keyshortcuts"]} Enter ${ariaKeyShortcuts("attachments-fold")}`}
            onClick={() => onSelect(stack)}
            onKeyDown={(event) => {
              if (matchesShortcut(event, "attachments-fold")) {
                event.preventDefault();
                event.stopPropagation();
                const next = event.key === "ArrowRight";
                if (next !== open) onOpenChange(stack.id, next);
              } else {
                roving.onKeyDown(event);
              }
            }}
          >
            {open ? (
              <>
                <span className="attachment-stack-source" id={captionId}>
                  {unread && <span className="sr-only">Not opened yet</span>}
                  {source.kind === "ticket" ? (
                    <StatusIcon
                      status={source.status}
                      own={source.project_status}
                      size={14}
                    />
                  ) : source.kind === "document" ? (
                    <DesktopIcon name="FileText" size={14} />
                  ) : (
                    <DesktopIcon name="Layers" size={14} />
                  )}
                  {reference && (
                    <Reference>
                      <SearchHighlight text={reference} terms={[query]} />
                    </Reference>
                  )}
                </span>
                <span className="attachment-set-title">
                  <SearchHighlight text={source.title} terms={[query]} />
                </span>
                <Count>{size}</Count>
              </>
            ) : (
              <CollapsedStack
                stack={stack}
                count={count}
                unread={unread}
                reference={
                  reference ?? (source.kind === "plan" ? "Plan" : "Document")
                }
                captionId={captionId}
                query={query}
                thumbnailStorage={thumbnailStorage}
              />
            )}
          </button>
          <span className="attachment-stack-toggle">
            <IconButton
              type="button"
              label={`${open ? "Collapse" : "Expand"} stack for ${source.title}`}
              tooltipSide="top"
              size="icon-card"
              tabIndex={-1}
              aria-expanded={open}
              aria-controls={open ? listId : undefined}
              onClick={() => {
                main.current?.focus();
                onOpenChange(stack.id, !open);
              }}
            >
              <DesktopIcon
                name={open ? "ChevronDown" : "ChevronRight"}
                size={14}
              />
            </IconButton>
          </span>
        </div>
      </Item>
      {open && (
        <ul
          id={listId}
          className="attachment-rows attachment-stack-files"
          aria-label={source.title}
        >
          {compact ? (
            <DeferredStackRows
              stackId={stack.id}
              source={source}
              ids={attachmentStackIds(stack)}
              filtered={compact.filtered}
              defer={defer}
              onStackSettled={onStackSettled}
              onStackMembers={onStackMembers}
              openedHere={openedHere}
              renderRow={renderMember}
            />
          ) : (
            stack.files.map(renderMember)
          )}
        </ul>
      )}
    </li>
  );
}

function DeferredStackRows({
  stackId,
  source,
  ids,
  filtered,
  defer,
  openedHere,
  renderRow,
  onStackSettled,
  onStackMembers,
}: {
  stackId: string;
  source: AttachmentStack["source"];
  ids: readonly string[];
  filtered: boolean;
  defer: boolean;
  openedHere: ReadonlyMap<string, string> | undefined;
  renderRow: (row: AttachmentBrowseRow) => ReactNode;
  onStackSettled: (() => void) | undefined;
  onStackMembers: StackMembersChanged | undefined;
}) {
  // The full contact sheet can include more than this navigator stack.
  const members = useAttachmentContactSheet(
    source,
    filtered ? ids : undefined,
    defer,
  );
  const byId = new Map(members.value?.map((row) => [row.attachment.id, row]));
  const ordered = members.value && ids.flatMap((id) => byId.get(id) ?? []);
  const rows =
    ordered && openedHere ? applyAttachmentOpens(ordered, openedHere) : ordered;
  const rendered = rows?.map(({ attachment }) => attachment.id).join("\n");
  useLayoutEffect(() => {
    if (!onStackMembers || !rendered) return;
    onStackMembers(stackId, rendered.split("\n"));
    return () => onStackMembers(stackId);
  }, [onStackMembers, rendered, stackId]);
  useLayoutEffect(() => {
    if (members.value || members.failure) onStackSettled?.();
  });
  return (
    <>
      {members.failure && (
        <li>
          <FailureAlert
            size="compact"
            failure={members.failure}
            onRetry={members.retry}
          />
        </li>
      )}
      {rows
        ? rows.map(renderRow)
        : !members.failure && (
            <li data-loading-file-rows="">
              <FilesListLoading label="Loading stack files" count={2} />
            </li>
          )}
    </>
  );
}

function CollapsedStack({
  stack,
  count,
  unread,
  reference,
  captionId,
  query,
  thumbnailStorage,
}: {
  stack: AttachmentStack;
  count: string;
  unread: boolean;
  reference: string;
  captionId: string;
  query: string;
  thumbnailStorage: ThumbnailStorage;
}) {
  const { source } = stack;
  let newest = stack.compact?.newest ?? null;
  let newestTime = -Infinity;
  for (const { attachment } of stack.compact ? [] : stack.files) {
    const addedAt = attachment.added_at;
    if (addedAt) {
      const time = Date.parse(addedAt);
      if (time > newestTime) {
        newest = addedAt;
        newestTime = time;
      }
    }
  }
  const stills = attachmentStackThumbnails(stack);
  const name = useRef<HTMLSpanElement>(null);
  const { width, measure } = useFilenameMeasure(name, false);
  // A title too long for two lines keeps to one, even on the open row.
  const long =
    measure !== null &&
    width > 2 &&
    fitName(source.title, measure, width - 2).cut;
  const time = newest ? listTime(newest) : null;
  return (
    <>
      <span className="attachment-stack-stills" aria-hidden="true">
        {stills.map(({ attachment }) => (
          <AttachmentThumbnail
            key={attachment.id}
            file={attachment}
            size="stack"
            storage={thumbnailStorage(attachment.id)}
          />
        ))}
      </span>
      <span className="attachment-mrow-text">
        <span
          ref={name}
          className="attachment-mrow-name"
          data-long={long || undefined}
        >
          <SearchHighlight text={source.title} terms={[query]} />
        </span>
        <span className="attachment-mrow-caption" id={captionId}>
          {unread && <FileUnreadDot />}
          <span className="attachment-mrow-caption-text">
            {count}
            {time && newest && (
              <>
                {" · "}
                <Tooltip content={formatDateTime(newest)}>
                  <time dateTime={newest}>{time}</time>
                </Tooltip>
              </>
            )}
            {" · "}
            <SearchHighlight text={reference} terms={[query]} />
          </span>
        </span>
      </span>
    </>
  );
}
