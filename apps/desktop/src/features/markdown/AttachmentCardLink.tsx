import { useContext, useEffect, useState, type MouseEventHandler } from "react";
import { File } from "lucide-react";
import { AttachmentCard } from "@/features/attachments/AttachmentCard";
import { AttachmentLink } from "@/features/attachments/AttachmentLink";
import type { ReferenceReplacement } from "@/features/attachments/AttachmentPreview";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import { PlacePreview } from "@/features/attachments/AttachmentPlace";
import { FileCard } from "@/features/attachments/FileCard";
import { attachments } from "@/lib/api/attachments";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useAvailability } from "@/features/sync-review/availability";

/**
 * An attachment link that stands alone on its line, as a card. The viewer opens
 * on the exact reference. A reference that can't be resolved stays an ordinary
 * link, and until it is known the card holds its place with the authored label.
 */
export function AttachmentCardLink({
  uri,
  label,
  onReplace,
}: {
  uri: string;
  label: string | undefined;
  onReplace?: ReferenceReplacement | undefined;
}) {
  const change = useWorkspaceChange();
  const [found, setFound] = useState<
    | {
        uri: string;
        file: Awaited<ReturnType<typeof attachments.resolve>> | null;
      }
    | undefined
  >();
  // The reference and replacement the viewer opened on: a later edit of the text
  // must not retarget an open viewer or its Replace picker.
  const [opened, setOpened] = useState<{
    uri: string;
    replace: typeof onReplace;
  } | null>(null);
  const openInPane = useContext(AttachmentOpenInPane);
  const open: MouseEventHandler<HTMLButtonElement> = (event) => {
    if (openInPane)
      openInPane(uri, label ?? found?.file?.display_name, event.currentTarget);
    else setOpened({ uri, replace: onReplace });
  };
  useEffect(() => {
    let current = true;
    attachments.resolve(uri).then(
      (file) => current && setFound({ uri, file }),
      () => current && setFound({ uri, file: null }),
    );
    return () => {
      current = false;
    };
  }, [uri, change]);
  // A Replace rewrites the address in place: until the new one answers the card keeps
  // showing the file it had, so it stays one element and focus can come back to it.
  const file = found?.file;
  const kept = file?.kept_version;
  const availability = useAvailability(
    file && !kept && file.kind === "local_snapshot" ? [file.id] : [],
  );
  if (file === null)
    return (
      <AttachmentLink uri={uri} onReplace={onReplace}>
        {label ?? "Attachment"}
      </AttachmentLink>
    );
  return (
    <>
      {file ? (
        <AttachmentCard
          file={kept ? { ...file, id: `${file.id}~${kept.id}` } : file}
          label={label}
          keptVersionLabel={kept?.label ?? undefined}
          storage={kept ? undefined : availability.of(file.id)}
          storageKnown={Boolean(kept) || availability.known}
          onOpen={open}
        />
      ) : (
        <FileCard
          name={label ?? "Attachment"}
          caption=""
          glyph={<File aria-hidden="true" />}
          label="FILE"
          onOpen={open}
        />
      )}
      {opened && (
        <PlacePreview
          uri={opened.uri}
          onClose={() => setOpened(null)}
          onReplace={opened.replace}
        />
      )}
    </>
  );
}
