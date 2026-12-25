import {
  useDeferredValue,
  useLayoutEffect,
  useState,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { GroupHeader, PagedGroupBody } from "@/components/ui/grouped-list";
import type { GroupedListItemProps } from "@/components/ui/use-grouped-list";
import type { AttachmentListEntry } from "./attachment-list-entries";
import { useSteady } from "@/lib/steady";
import { formatSize } from "./format-size";
import { FilesListLoading } from "./FilesListLoading";
import type { useAttachmentWork } from "./use-attachment-work";

type WorkView = ReturnType<typeof useAttachmentWork>;

/** More list lines than a tall window shows. */
const FIRST_LINES = 40;

/** The groups and rows that fill the first screen. */
function firstScreen(groups: WorkView["groups"]): WorkView["groups"] {
  let room = FIRST_LINES;
  return groups.flatMap((group) => {
    if (room <= 0) return [];
    room -= 1;
    if (!group.open) return [group];
    const entries = group.entries.slice(0, room);
    room -= entries.length;
    return [{ ...group, entries }];
  });
}

/** A Plan shows its first rows, then one line with the number of files left. */
const FIRST = 8;

function filesIn(entry: AttachmentListEntry) {
  if (!("id" in entry)) return 1;
  return entry.compact ? entry.compact.members.length : entry.files.length;
}

function FoldedRows({
  entries,
  render,
}: {
  entries: readonly AttachmentListEntry[];
  render: (entries: readonly AttachmentListEntry[]) => ReactNode;
}) {
  const [all, setAll] = useState(false);
  if (entries.length <= FIRST + 1) return render(entries);
  const left = entries
    .slice(FIRST)
    .reduce((sum, entry) => sum + filesIn(entry), 0);
  return (
    <>
      {render(all ? entries : entries.slice(0, FIRST))}
      <div className="attachment-more">
        <Button
          variant="ghost"
          size="sm"
          aria-expanded={all}
          onClick={() => setAll(!all)}
        >
          {all ? "Show fewer" : `Show ${left.toLocaleString("en-US")} more`}
        </Button>
      </div>
    </>
  );
}

export function AttachmentWorkList({
  view,
  item,
  renderRows,
  onCleanup,
  whole,
  onWhole,
}: {
  view: WorkView;
  item: (id: string) => GroupedListItemProps;
  renderRows: (
    entries: readonly AttachmentListEntry[],
    label: string,
  ) => ReactNode;
  onCleanup: () => void;
  /** Draw every row at once: the list is scrolled past its first screen. */
  whole: boolean;
  /** Runs when the rows below the first screen are in. */
  onWhole: () => void;
}) {
  // The first screen is painted before the rows below it are built.
  const complete = useDeferredValue(true, whole);
  const settle = useSteady(onWhole);
  useLayoutEffect(() => {
    if (complete) settle();
  }, [complete, settle]);
  const groups = complete ? view.groups : firstScreen(view.groups);
  return (
    <>
      {groups.map(({ plan, id, open, count, entries, folded_count }) => {
        const label = plan?.name ?? "Open tickets";
        return (
          <section
            key={id}
            className="attachment-work-group"
            data-open={open || undefined}
          >
            <GroupHeader
              label={label}
              count={count}
              open={open}
              onOpenChange={(next) => view.folds.setOpen(id, next)}
              roving={item(id)}
              foldShortcut="attachments-fold"
            />
            {open &&
              (folded_count === undefined ? (
                <FoldedRows
                  entries={entries}
                  render={(shown) => renderRows(shown, label)}
                />
              ) : view.failure ? null : (
                <div data-loading-file-rows="">
                  <FilesListLoading count={2} label={`Loading ${label}`} />
                </div>
              ))}
          </section>
        );
      })}
      {complete && view.finishedCount > 0 && (
        <section
          className="attachment-work-group attachment-finished-group"
          data-open={view.finished.open || undefined}
        >
          <GroupHeader
            label="Finished work"
            count={view.finishedCount}
            open={view.finished.open}
            onOpenChange={(next) => view.folds.setOpen("finished", next)}
            roving={item("finished")}
            foldShortcut="attachments-fold"
          />
          <PagedGroupBody
            page={{ ...view.finished, retainOnFailure: true }}
            loading={
              <FilesListLoading count={2} label="Loading Finished work" />
            }
            noun="files"
          >
            {() => renderRows(view.finishedEntries, "Finished work")}
          </PagedGroupBody>
        </section>
      )}
      {complete && view.unusedCount > 0 && (
        <section className="attachment-work-group">
          <GroupHeader
            label={`Unused · ${formatSize(view.work?.unused_size_bytes ?? 0)}`}
            count={view.unusedCount}
            open={view.unused.open}
            onOpenChange={(next) => view.folds.setOpen("unused", next)}
            roving={item("unused")}
            foldShortcut="attachments-fold"
          />
          {view.unused.open && (
            <div className="attachment-group-action">
              <Button size="sm" variant="ghost" onClick={onCleanup}>
                Clean up…
              </Button>
            </div>
          )}
          <PagedGroupBody
            page={{ ...view.unused, retainOnFailure: true }}
            loading={
              <FilesListLoading count={2} label="Loading Unused files" />
            }
            noun="files"
          >
            {(rows) => renderRows(rows, "Unused files")}
          </PagedGroupBody>
        </section>
      )}
    </>
  );
}
