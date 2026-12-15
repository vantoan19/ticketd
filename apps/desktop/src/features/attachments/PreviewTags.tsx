import { Button } from "@/components/ui/button";
import { FailureState } from "@/components/ui/failure-alert";
import { useLibraryTagDisplay } from "@/features/tags/library-tags";
import { SavedItemTagPicker } from "@/features/tags/SavedItemTagPicker";
import { TicketTagPill } from "@/features/tickets/TicketTagPill";
import { attachments } from "@/lib/api/attachments";
import { matchesShortcut } from "@/lib/shortcuts";
import { fillRead, read, useRead, useWrote } from "@/lib/workspace-reads";

const fileTags = read({
  key: "attachment-tags",
  call: attachments.tags,
  failure: "load file tags",
});

/** The file's assignments stay readable when the preview bytes are unavailable. */
export function PreviewTags({
  id,
  readOnly = false,
}: {
  id: string;
  readOnly?: boolean;
}) {
  const tags = useRead(fileTags, id);
  const wrote = useWrote();
  const display = useLibraryTagDisplay("files", !!tags.value?.length);
  const names = tags.value;
  return (
    <section
      className="attachment-preview-tags"
      aria-label="Tags"
      onKeyDown={(event) => {
        // The picker is inside Details, including events from its portal.
        if (matchesShortcut(event, "attachments-details"))
          event.stopPropagation();
      }}
    >
      <div className="attachment-preview-tags-heading">
        <h3>Tags</h3>
        {!readOnly && names !== undefined && (
          <SavedItemTagPicker
            collection="files"
            names={names}
            side="left"
            anchor={
              <span className="attachment-preview-tag-anchor" aria-hidden />
            }
            onToggle={async (name, present) => {
              try {
                await attachments.setOrdinaryTag(id, name, present);
              } catch (error) {
                await tags.retry();
                throw error;
              }
              await wrote();
            }}
            onGroupChange={async (groupId, expectedTagId, nextTagId) => {
              try {
                const updated = await attachments.setTagGroupValue(
                  id,
                  groupId,
                  expectedTagId,
                  nextTagId,
                );
                void wrote({ fills: [fillRead(fileTags, id, updated)] });
              } catch (error) {
                // A guarded write may have lost a race to another view or the CLI.
                await tags.retry();
                throw error;
              }
            }}
          >
            <Button type="button" variant="ghost" size="xs">
              {names.length ? "Edit tags" : "Add tags"}
            </Button>
          </SavedItemTagPicker>
        )}
      </div>
      {tags.failure && (
        <FailureState
          size="inline"
          failure={tags.failure}
          onRetry={() => void tags.retry()}
        />
      )}
      {!!names?.length && (
        <div className="attachment-preview-tag-pills">
          {display.tagsFor(names).map((tag) => (
            <TicketTagPill
              key={tag.name}
              tag={tag}
              size="property"
              disclosure="focus"
            />
          ))}
        </div>
      )}
    </section>
  );
}
