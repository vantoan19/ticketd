import { memo, useMemo } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Item } from "@/components/ui/item";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import {
  sameRowProps,
  type GroupedListItemProps,
} from "@/components/ui/use-grouped-list";
import { instructionModeCopy } from "@/features/instructions/mode-copy";
import { handleLibraryRowTagNavigation } from "@/features/tags/library-tags";
import { LibraryRowTags } from "@/features/tags/LibraryRowTags";
import type { TicketTagDisplay } from "@/features/tickets/ticket-tag-display";
import { formatDateTime, listTime } from "@/lib/format";
import { matchesShortcut, shortcutLabel } from "@/lib/shortcuts";
import { useWrote } from "@/lib/workspace-reads";
import type { DocumentSummary } from "./api";
import { DocumentRowMenu } from "./DocumentRowMenu";
import { documentRowContext, groupRowContext } from "./row-context";
import { highlight } from "./search-match";

/** A one-line thought is its own heading and snippet; show it once. */
function sameText(a: string, b: string) {
  const norm = (text: string) =>
    text.replace(/\s+/g, " ").replace(/…$/, "").trim().toLowerCase();
  return norm(a) === norm(b);
}

/** The dot between the parts of a row's meta line. */
const separator = <span aria-hidden="true">·</span>;

/**
 * A row at ticket density (DL-06): the title, then one meta line (origin, tags, date); the
 * snippet only in search results. It draws again only when something it shows changed, so
 * what it calls stays the same function.
 */
export const DocumentRow = memo(function DocumentRow({
  doc,
  occurrence,
  roving,
  selected,
  pinned,
  unread,
  activeGuide,
  inTrash,
  grouped,
  passage,
  mark,
  sectionTag,
  tagsFor,
  onOpen,
  onOpenGraph,
  onOpenTicket,
  onPin,
  onRestore,
  onTagClick,
  onFailure,
}: {
  doc: DocumentSummary;
  /** Names the row: grouped by tag, a Document has one under each of its tags. */
  occurrence: string;
  roving: GroupedListItemProps;
  selected: boolean;
  pinned: boolean;
  unread: boolean;
  activeGuide: boolean;
  inTrash: boolean;
  /** It sits under a header that names its Plan, so it does not repeat it. */
  grouped: boolean;
  /** Shows the passage that a search found. */
  passage: boolean;
  /** The words to highlight. */
  mark: string;
  sectionTag: string | undefined;
  tagsFor: (names: readonly string[]) => TicketTagDisplay[];
  /** Its date reads differently tomorrow. */
  today: number;
  onOpen: (id: string) => void;
  onOpenGraph: ((id: string) => void) | null;
  onOpenTicket: (reference: string) => void;
  onPin: (doc: DocumentSummary, pinned: boolean) => void;
  onRestore: (doc: DocumentSummary, occurrence: string) => void;
  onTagClick: (name: string) => void;
  onFailure: (action: string, retry: () => void, reason: unknown) => void;
}) {
  const wrote = useWrote();
  const date = doc.updated_at ? listTime(doc.updated_at) : "";
  const context =
    doc.role?.kind === "workflow_guide"
      ? activeGuide
        ? "Active workflow guide"
        : "Workflow guide"
      : doc.role?.kind === "instructions"
        ? doc.instruction_project
          ? `${doc.instruction_project.name}${doc.instruction_project.archived ? " (archived)" : ""} · ${instructionModeCopy(doc.instruction_mode ?? "append").state}`
          : "Workspace"
        : grouped
          ? groupRowContext(doc)
          : documentRowContext(doc);
  const snippet =
    passage && doc.snippet && !sameText(doc.snippet, doc.heading)
      ? doc.snippet
      : "";
  // A row with a passage hides its meta line; the button describes itself with it instead,
  // and the unread dot moves in front of the passage.
  const metaId = snippet
    ? `document-meta-${encodeURIComponent(occurrence)}`
    : undefined;
  const tags = useMemo(
    () => tagsFor(doc.tags ?? []).filter(({ name }) => name !== sectionTag),
    [tagsFor, doc.tags, sectionTag],
  );
  const archivedInstruction = Boolean(doc.instruction_project?.archived);
  const dot = unread && (
    <span role="img" aria-label="Not opened yet">
      <StatusDot tone="unread" size={6} />
    </span>
  );
  const open = () => onOpen(doc.id);
  const togglePin = () => onPin(doc, !pinned);
  return (
    <DocumentRowMenu
      id={doc.id}
      heading={doc.heading}
      trashed={inTrash}
      pinned={pinned}
      canTrash={doc.role?.kind !== "workflow_guide" && !archivedInstruction}
      canPin={!archivedInstruction}
      selected={selected}
      onOpen={open}
      onOpenGraph={onOpenGraph ? () => onOpenGraph(doc.id) : undefined}
      onTogglePin={togglePin}
      onOpenTicket={onOpenTicket}
      onChanged={() => {
        void wrote();
      }}
      onFailure={onFailure}
    >
      <Item asChild variant="navigator">
        <li
          data-open={selected || undefined}
          data-pinned={pinned || undefined}
          data-library-tag-row
          data-has-tag-preview={(tags.length > 0 && !snippet) || undefined}
          onKeyDown={handleLibraryRowTagNavigation}
        >
          <div className="document-list-content">
            <button
              type="button"
              className="document-list-open"
              aria-current={selected || undefined}
              aria-describedby={metaId}
              data-document-row={doc.id}
              data-library-row-start
              {...roving}
              aria-keyshortcuts={
                roving["aria-keyshortcuts"] +
                (snippet ? " Enter" : " ArrowRight Enter")
              }
              onKeyDown={(event) => {
                roving.onKeyDown(event);
                if (event.defaultPrevented) return;
                if (
                  matchesShortcut(event, "documents-pin") &&
                  !inTrash &&
                  !archivedInstruction
                ) {
                  event.preventDefault();
                  togglePin();
                } else if (event.key === "Enter") {
                  event.preventDefault();
                  open();
                }
              }}
              onClick={open}
            >
              <span className="document-list-title">
                {highlight(doc.heading, mark)}
              </span>
            </button>
            <p className="document-list-meta" id={metaId}>
              <span className="document-list-context">
                {!snippet && dot}
                {date && doc.updated_at && (
                  <Tooltip content={formatDateTime(doc.updated_at)}>
                    <time
                      className="document-list-date"
                      dateTime={doc.updated_at}
                      {...(!snippet && {
                        tabIndex: -1,
                        "data-library-row-time": "",
                      })}
                    >
                      {date}
                    </time>
                  </Tooltip>
                )}
                {date && context && separator}
                {context && <span className="truncate">{context}</span>}
                {doc.origin_ticket && (
                  <>
                    {(date || context) && separator}
                    <span className="document-origin">Update details</span>
                    {separator}
                    <span className="document-origin">{doc.origin_ticket}</span>
                  </>
                )}
              </span>
              {snippet ? (
                tags.length > 0 && (
                  <span>{tags.map((tag) => tag.name).join(", ")}</span>
                )
              ) : (
                <LibraryRowTags
                  tags={tags}
                  tagActionLabel={(name) => `Show Documents tagged ${name}`}
                  onTagClick={onTagClick}
                />
              )}
            </p>
            {snippet && (
              <p className="document-snippet">
                {dot}
                {highlight(snippet, mark)}
              </p>
            )}
          </div>
          {inTrash ? (
            <Button
              variant="outline"
              size="compact"
              data-restore
              tabIndex={-1}
              disabled={archivedInstruction}
              aria-label={`Restore ${doc.heading}`}
              onClick={() => onRestore(doc, occurrence)}
            >
              Restore
            </Button>
          ) : (
            <span className="document-list-pin">
              <IconButton
                tabIndex={-1}
                disabled={archivedInstruction}
                label={`${pinned ? "Unpin" : "Pin"} ${doc.heading}`}
                shortcut={shortcutLabel("documents-pin")}
                aria-pressed={pinned}
                onClick={togglePin}
              >
                <DesktopIcon name="Pin" size={14} />
              </IconButton>
            </span>
          )}
        </li>
      </Item>
    </DocumentRowMenu>
  );
}, sameRowProps);
