import { useContext, useEffect, useState } from "react";
import { ImageIcon } from "lucide-react";
import { AttachmentLink } from "@/features/attachments/AttachmentLink";
import type { ReferenceReplacement } from "@/features/attachments/AttachmentPreview";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import { PlacePreview } from "@/features/attachments/AttachmentPlace";
import { attachments } from "@/lib/api/attachments";
import { useWorkspaceScope } from "@/lib/workspace-change";
import { useAvailability } from "@/features/sync-review/availability";
import { attachmentLinkRead, useRead, useVisible } from "@/lib/workspace-reads";

/** Pictures larger than this keep their label; the preview still opens them. */
const INLINE_LIMIT = 5 * 1024 * 1024;
const IMAGE_FILE = /\.(png|jpe?g|gif|webp|bmp)$/i;

function useInlineImage(uri: string) {
  const scope = useWorkspaceScope();
  const visible = useVisible();
  const link = useRead(attachmentLinkRead, uri);
  const file = link.value;
  const kept = file?.kept_version;
  const candidate =
    file?.kind === "local_snapshot" &&
    !file.quarantined &&
    file.size_bytes !== null &&
    file.size_bytes <= INLINE_LIMIT &&
    IMAGE_FILE.test(file.original_filename)
      ? file
      : null;
  const availability = useAvailability(
    candidate && !kept ? [candidate.id] : [],
  );
  const workspace = uri.split("/")[3];
  const target =
    candidate && (kept ? `${candidate.id}~${kept.id}` : candidate.id);
  const locator = candidate?.locator;
  const eligible = Boolean(
    candidate &&
    link.current &&
    (kept ||
      (availability.currentFor(candidate.id) &&
        availability.hereFor(candidate.id))),
  );
  const [image, setImage] = useState<{
    scope: symbol;
    uri: string;
    url: string;
  }>();
  useEffect(() => {
    if (!visible || !eligible || !target || !workspace) return;
    let active = true;
    void attachments.preview(workspace, target).then(
      (info) => {
        if (!active) return;
        setImage(
          info.attachment.locator === locator &&
            info.status === "available" &&
            info.media_type?.startsWith("image/")
            ? {
                scope,
                uri,
                url: attachments.mediaUrl(
                  workspace,
                  target,
                  info.attachment.locator,
                ),
              }
            : undefined,
        );
      },
      () => {
        if (active) setImage(undefined);
      },
    );
    return () => {
      active = false;
    };
  }, [visible, eligible, target, workspace, scope, uri, locator]);

  return candidate &&
    !link.failure &&
    (kept ||
      (!availability.failureFor(candidate.id) &&
        availability.hereFor(candidate.id))) &&
    image?.scope === scope &&
    image.uri === uri
    ? image.url
    : null;
}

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
  const url = useInlineImage(uri);
  const openInPane = useContext(AttachmentOpenInPane);
  const [failed, setFailed] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const label = alt || "Attachment";
  if (!url || failed === url)
    return (
      <AttachmentLink uri={uri} onReplace={onReplace}>
        {label}
      </AttachmentLink>
    );
  return (
    <>
      <button
        type="button"
        className="markdown-image"
        aria-label={`Open ${label}`}
        onClick={(event) => {
          if (openInPane) openInPane(uri, label, event.currentTarget);
          else setOpen(true);
        }}
      >
        <img src={url} alt={alt} onError={() => setFailed(url)} />
      </button>
      {open && (
        <PlacePreview
          uri={uri}
          onClose={() => setOpen(false)}
          onReplace={onReplace}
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
      <ImageIcon aria-hidden="true" />
      {alt || url}
    </span>
  );
}
