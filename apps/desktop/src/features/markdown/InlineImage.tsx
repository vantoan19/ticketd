import { useContext, useState } from "react";
import { createPortal } from "react-dom";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureCaption } from "@/components/ui/failure-alert";
import { AttachmentLink } from "@/features/attachments/AttachmentLink";
import type { ReferenceReplacement } from "@/features/attachments/AttachmentPreview";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import { PlacePreview } from "@/features/attachments/AttachmentPlace";
import { InlineImageLink } from "./inline-image-link";
import { useInlineImage } from "./use-inline-image";

/**
 * An attachment image written into Markdown (`![Board](ticketd://attachment/…)`):
 * the picture itself, at most the column's width, and a click opens the shared
 * preview. A file that is not a picture, too large, or unavailable reads as its
 * label, a link to the same preview (detA MK-02).
 */
export function AttachmentImage({
  uri,
  alt,
  onReplace,
}: {
  uri: string;
  alt: string;
  onReplace?: ReferenceReplacement | undefined;
}) {
  const { url, replacing, failure, retry } = useInlineImage(uri);
  const openInPane = useContext(AttachmentOpenInPane);
  const notices = useContext(InlineImageLink);
  const [failed, setFailed] = useState<string | null>(null);
  const [opened, setOpened] = useState<{
    uri: string;
    replace: typeof onReplace;
  }>();
  const label = alt || "Attachment";
  const picture = url && failed !== url;
  const failureCaption = failure && (
    <FailureCaption as="span" failure={failure} onRetry={retry} showSentence />
  );
  const image = picture && (
    <img src={url} alt={alt} onError={() => setFailed(url)} />
  );
  if (notices !== undefined) {
    return (
      <>
        {image ? <span className="markdown-image">{image}</span> : label}
        {notices &&
          failureCaption &&
          createPortal(
            // Portals bubble through their React parents, including the authored link.
            <span onClick={(event) => event.stopPropagation()}>
              {failureCaption}
            </span>,
            notices,
          )}
      </>
    );
  }
  return (
    <>
      {!picture && !replacing ? (
        <AttachmentLink uri={uri} onReplace={onReplace}>
          {label}
        </AttachmentLink>
      ) : (
        <button
          type="button"
          className="markdown-image"
          data-name={alt || undefined}
          aria-label={`Open ${label}`}
          onClick={(event) => {
            if (openInPane) openInPane(uri, label, event.currentTarget);
            else setOpened({ uri, replace: onReplace });
          }}
        >
          {image || label}
        </button>
      )}
      {failureCaption}
      {opened && (
        <PlacePreview
          uri={opened.uri}
          onClose={() => setOpened(undefined)}
          onReplace={opened.replace}
        />
      )}
    </>
  );
}

/**
 * The same picture inside the rich editor, where it is one unit of the text:
 * an attachment draws its image, anything else reads as its label.
 */
export function EditorImage({ url, alt }: { url: string; alt: string }) {
  if (url.startsWith("ticketd://attachment/"))
    return <AttachmentImage uri={url} alt={alt} />;
  return (
    <span className="editor-image-label">
      <DesktopIcon name="Image" />
      {alt || url}
    </span>
  );
}
