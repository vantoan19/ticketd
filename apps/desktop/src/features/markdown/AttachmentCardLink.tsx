import { useContext, useState, type MouseEventHandler } from "react";
import { AttachmentCard } from "@/features/attachments/AttachmentCard";
import { AttachmentLink } from "@/features/attachments/AttachmentLink";
import { FileIcon } from "@/features/attachments/AttachmentThumbnail";
import { extensionLabel, fileType } from "@/features/attachments/file-words";
import type { ReferenceReplacement } from "@/features/attachments/AttachmentPreview";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import { PlacePreview } from "@/features/attachments/AttachmentPlace";
import { FileCard } from "@/features/attachments/FileCard";
import { useRead } from "@/lib/workspace-reads";
import { attachmentLinkRead } from "@/lib/workspace-reads/attachment-reads";
import { FailureCaption } from "@/components/ui/failure-alert";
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
  const resolved = useRead(attachmentLinkRead, uri, { keepPreviousData: true });
  const file = resolved.value;
  // The reference and replacement the viewer opened on: a later edit of the text
  // must not retarget an open viewer or its Replace picker.
  const [opened, setOpened] = useState<{
    uri: string;
    replace: typeof onReplace;
  } | null>(null);
  const openInPane = useContext(AttachmentOpenInPane);
  const open: MouseEventHandler<HTMLButtonElement> = (event) => {
    if (openInPane)
      openInPane(uri, label ?? file?.display_name, event.currentTarget);
    else setOpened({ uri, replace: onReplace });
  };
  const kept = file?.kept_version;
  const availability = useAvailability(
    file && !kept && file.kind === "local_snapshot" ? [file.id] : [],
  );
  if ((file === null || (!file && resolved.failure)) && !openInPane)
    return (
      <>
        <AttachmentLink uri={uri} onReplace={onReplace}>
          {label ?? "Attachment"}
        </AttachmentLink>
        {resolved.failure && (
          <FailureCaption
            failure={resolved.failure}
            onRetry={resolved.retry}
            showSentence
          />
        )}
      </>
    );
  const failure = resolved.failure
    ? { failure: resolved.failure, onRetry: resolved.retry }
    : file && !kept
      ? availability.failedRead([file.id])
      : undefined;
  const fallback = label ?? "Attachment";
  const fallbackType = fileType(fallback);
  const card = file ? (
    <AttachmentCard
      file={kept ? { ...file, id: `${file.id}~${kept.id}` } : file}
      label={label}
      keptVersionLabel={kept?.label ?? undefined}
      storage={kept ? undefined : availability.of(file.id)}
      storageKnown={
        Boolean(kept) ||
        (availability.knownFor(file.id) && !availability.omittedFor(file.id))
      }
      storageCurrent={
        resolved.current && (Boolean(kept) || availability.currentFor(file.id))
      }
      showTextExcerpt={Boolean(openInPane)}
      onOpen={open}
    />
  ) : (
    <FileCard
      name={fallback}
      caption={openInPane ? fallbackType.word : ""}
      glyph={<FileIcon family={openInPane ? fallbackType.family : "file"} />}
      label={openInPane ? extensionLabel(fallback) : "FILE"}
      onOpen={open}
    />
  );
  return (
    <>
      {openInPane ? <div data-chat-file-opener="">{card}</div> : card}
      {failure && <FailureCaption showSentence {...failure} />}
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
