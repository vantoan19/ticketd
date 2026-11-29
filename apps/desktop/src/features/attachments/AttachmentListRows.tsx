import { useId, useRef, type ReactNode } from "react";
import { ChevronDown, ChevronRight, FileText, Layers } from "lucide-react";
import { Count } from "@/components/ui/count";
import { IconButton } from "@/components/ui/icon-button";
import { Item } from "@/components/ui/item";
import { Reference } from "@/components/ui/reference";
import { SearchHighlight } from "@/components/ui/search-highlight";
import { Tooltip } from "@/components/ui/tooltip";
import type {
  GroupedListItemProps,
  useGroupFolds,
} from "@/components/ui/use-grouped-list";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { AttachmentBrowseRow } from "@/lib/api/attachments";
import { formatDateTime, listTime } from "@/lib/format";
import { ariaKeyShortcuts, matchesShortcut } from "@/lib/shortcuts";
import { FileUnreadDot } from "./AttachmentRow";
import { AttachmentThumbnail } from "./AttachmentThumbnail";
import type {
  AttachmentListEntry,
  AttachmentStack,
} from "./attachment-list-entries";

export function AttachmentListRows({
  entries,
  label,
  folds,
  item,
  renderRow,
  isThumbnailAvailable,
  onSelectStack,
  selectedStackId,
  query = "",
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
  isThumbnailAvailable: (id: string) => boolean;
  onSelectStack?: (stack: AttachmentStack) => void;
  selectedStackId?: string | undefined;
  query?: string;
}) {
  return (
    <ul className="attachment-rows" aria-label={label}>
      {entries.map((entry) =>
        "files" in entry ? (
          <AttachmentStackRow
            key={entry.id}
            stack={entry}
            open={folds.isOpen(entry.id, false)}
            selected={selectedStackId === entry.id}
            onOpenChange={(open) => folds.setOpen(entry.id, open)}
            roving={item(entry.id)}
            renderRow={renderRow}
            isThumbnailAvailable={isThumbnailAvailable}
            onSelect={onSelectStack}
            query={query}
          />
        ) : (
          renderRow(entry)
        ),
      )}
    </ul>
  );
}

function AttachmentStackRow({
  stack,
  open,
  selected,
  onOpenChange,
  roving,
  renderRow,
  isThumbnailAvailable,
  onSelect,
  query,
}: {
  stack: AttachmentStack;
  open: boolean;
  selected: boolean;
  onOpenChange: (open: boolean) => void;
  roving: GroupedListItemProps;
  renderRow: (
    row: AttachmentBrowseRow,
    homeInSet?: boolean,
    stack?: AttachmentStack,
  ) => ReactNode;
  isThumbnailAvailable: (id: string) => boolean;
  onSelect: ((stack: AttachmentStack) => void) | undefined;
  query: string;
}) {
  const main = useRef<HTMLButtonElement>(null);
  const listId = useId();
  const captionId = useId();
  const { source, files } = stack;
  const unread = files.some((file) => !file.opened);
  const count = `${files.length} ${files.length === 1 ? "file" : "files"}`;
  const reference =
    source.kind === "ticket"
      ? source.reference
      : source.kind === "document" && source.spec
        ? "Spec"
        : null;
  const Chevron = open ? ChevronDown : ChevronRight;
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
            onClick={() => onSelect?.(stack)}
            onKeyDown={(event) => {
              if (matchesShortcut(event, "attachments-fold")) {
                event.preventDefault();
                event.stopPropagation();
                const next = event.key === "ArrowRight";
                if (next !== open) onOpenChange(next);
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
                    <StatusIcon status={source.status} size={14} />
                  ) : source.kind === "document" ? (
                    <FileText size={14} aria-hidden="true" />
                  ) : (
                    <Layers size={14} aria-hidden="true" />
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
                <Count>{files.length}</Count>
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
                isThumbnailAvailable={isThumbnailAvailable}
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
                onOpenChange(!open);
              }}
            >
              <Chevron />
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
          {files.map((row) =>
            renderRow(
              row,
              source.kind === row.home?.kind && source.id === row.home.id,
              stack,
            ),
          )}
        </ul>
      )}
    </li>
  );
}

function CollapsedStack({
  stack,
  count,
  unread,
  reference,
  captionId,
  query,
  isThumbnailAvailable,
}: {
  stack: AttachmentStack;
  count: string;
  unread: boolean;
  reference: string;
  captionId: string;
  query: string;
  isThumbnailAvailable: (id: string) => boolean;
}) {
  const { source, files } = stack;
  let newest: string | null = null;
  let newestTime = -Infinity;
  for (const { attachment } of files) {
    const addedAt = attachment.added_at;
    if (addedAt) {
      const time = Date.parse(addedAt);
      if (time > newestTime) {
        newest = addedAt;
        newestTime = time;
      }
    }
  }
  const stills = [
    ...files.filter(({ family }) => family === "image"),
    ...files.filter(({ family }) => family !== "image"),
  ].slice(0, 3);
  const time = newest ? listTime(newest) : null;
  return (
    <>
      <span className="attachment-stack-stills" aria-hidden="true">
        {stills.map(({ attachment }) => (
          <AttachmentThumbnail
            key={attachment.id}
            file={attachment}
            size="stack"
            available={isThumbnailAvailable(attachment.id)}
          />
        ))}
      </span>
      <span className="attachment-mrow-text">
        <span className="attachment-mrow-name">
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
