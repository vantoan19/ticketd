import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { GroupHeader, PagedGroupBody } from "@/components/ui/grouped-list";
import type { GroupedListItemProps } from "@/components/ui/use-grouped-list";
import type { AttachmentListEntry } from "./attachment-list-entries";
import { formatSize } from "./format-size";
import { FilesListLoading } from "./FilesListLoading";
import type { useAttachmentWork } from "./use-attachment-work";

export function AttachmentWorkList({
  view,
  item,
  renderRows,
  onCleanup,
}: {
  view: ReturnType<typeof useAttachmentWork>;
  item: (id: string) => GroupedListItemProps;
  renderRows: (
    entries: readonly AttachmentListEntry[],
    label: string,
  ) => ReactNode;
  onCleanup: () => void;
}) {
  return (
    <>
      {view.groups.map((group) => {
        const { plan, id, open, count, shown, more, folded_count } = group;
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
                <>
                  {renderRows(shown, label)}
                  {more && (
                    <div className="attachment-more">
                      <Button
                        variant="ghost"
                        size="sm"
                        aria-expanded={more.all}
                        onClick={() => view.toggleWhole(id)}
                      >
                        {more.all
                          ? "Show fewer"
                          : `Show ${more.left.toLocaleString("en-US")} more`}
                      </Button>
                    </div>
                  )}
                </>
              ) : view.failure ? null : (
                <div data-loading-file-rows="">
                  <FilesListLoading count={2} label={`Loading ${label}`} />
                </div>
              ))}
          </section>
        );
      })}
      {view.finishedCount > 0 && (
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
      {view.unusedCount > 0 && (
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
