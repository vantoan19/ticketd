import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { GroupHeader, PagedGroupBody } from "@/components/ui/grouped-list";
import type { GroupedListItemProps } from "@/components/ui/use-grouped-list";
import type { AttachmentBrowseRow } from "@/lib/api/attachments";
import { formatSize } from "./format-size";
import type { useAttachmentWork } from "./use-attachment-work";

export function AttachmentWorkList({
  view,
  item,
  renderRow,
  onCleanup,
}: {
  view: ReturnType<typeof useAttachmentWork>;
  item: (id: string) => GroupedListItemProps;
  renderRow: (row: AttachmentBrowseRow) => ReactNode;
  onCleanup: () => void;
}) {
  const renderRows = (rows: AttachmentBrowseRow[], label: string) => (
    <ul className="attachment-rows" aria-label={label}>
      {rows.map(renderRow)}
    </ul>
  );
  return (
    <>
      {view.groups.map(({ plan, id, open, files }) => {
        const label = plan?.name ?? "Open tickets";
        return (
          <section key={id}>
            <GroupHeader
              label={label}
              count={files.length}
              open={open}
              onOpenChange={(next) => view.setOpen(id, next)}
              roving={item(id)}
              foldShortcut="attachments-fold"
            />
            {open && renderRows(files, label)}
          </section>
        );
      })}
      {view.finishedCount > 0 && (
        <section>
          <GroupHeader
            label="Finished work"
            count={view.finishedCount}
            open={view.finished.open}
            onOpenChange={(next) => view.setOpen("finished", next)}
            roving={item("finished")}
            foldShortcut="attachments-fold"
          />
          <PagedGroupBody
            page={view.finished}
            loadingText="Loading Finished work…"
            noun="files"
          >
            {(rows) => renderRows(rows, "Finished work")}
          </PagedGroupBody>
        </section>
      )}
      {view.unusedCount > 0 && (
        <section>
          <GroupHeader
            label={`Unused · ${formatSize(view.work?.unused_size_bytes ?? 0)}`}
            count={view.unusedCount}
            open={view.unused.open}
            onOpenChange={(next) => view.setOpen("unused", next)}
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
            page={view.unused}
            loadingText="Loading Unused files…"
            noun="files"
          >
            {(rows) => renderRows(rows, "Unused files")}
          </PagedGroupBody>
        </section>
      )}
    </>
  );
}
