import { useContext, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureCaption } from "@/components/ui/failure-alert";
import { AttachmentLink } from "@/features/attachments/AttachmentLink";
import { attachmentVersionPreviewRead } from "@/features/attachments/file-reads";
import type { ReferenceReplacement } from "@/features/attachments/AttachmentPreview";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import { PlacePreview } from "@/features/attachments/AttachmentPlace";
import { attachments } from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWorkspaceChange, useWorkspaceScope } from "@/lib/workspace-change";
import { useAvailability } from "@/features/sync-review/availability";
import {
  attachmentLinkRead,
  skip,
  useRead,
  useVisible,
} from "@/lib/workspace-reads";

import { InlineImageLink } from "./inline-image-link";

/** Pictures larger than this keep their label; the preview still opens them. */
const INLINE_LIMIT = 5 * 1024 * 1024;
const IMAGE_FILE = /\.(png|jpe?g|gif|webp|bmp)$/i;

export function useInlineImage(uri: string) {
  const scope = useWorkspaceScope();
  const change = useWorkspaceChange();
  const visible = useVisible();
  const link = useRead(attachmentLinkRead, uri);
  const file = link.value;
  const kept = file?.kept_version;
  const candidate =
    file?.kind === "local_snapshot" &&
    !file.quarantined &&
    (!file.purge_state || file.purge_state === "retained") &&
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
  const isKept = Boolean(kept);
  const retained = useRead(
    attachmentVersionPreviewRead,
    isKept && target && workspace ? { workspace, target } : skip,
    { active: eligible },
  );
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<{
    scope: symbol;
    key: string;
    uri: string;
    change: number;
    attempt: number;
    url?: string;
    failure?: FailureDescription;
  }>();
  const key = JSON.stringify([uri, target, locator]);
  const [retainedVisit, setRetainedVisit] = useState<{
    scope: symbol;
    key: string;
  }>();
  const sameRetainedVisit =
    retainedVisit?.scope === scope && retainedVisit.key === key;
  const retainedFacts = retained.value;
  const canDrawRetained = visible && eligible && retained.current;
  const retainedUrl =
    (canDrawRetained || sameRetainedVisit) &&
    retainedFacts?.status === "available" &&
    retainedFacts.media_type?.startsWith("image/") &&
    retainedFacts.attachment.locator === locator &&
    target &&
    workspace
      ? attachments.mediaUrl(workspace, target, locator)
      : undefined;
  if (canDrawRetained && retainedUrl && !sameRetainedVisit) {
    setRetainedVisit({ scope, key });
  } else if (retainedVisit && !sameRetainedVisit) {
    setRetainedVisit(undefined);
  }
  const selected =
    result?.scope === scope && result.key === key ? result : undefined;
  const answered = selected?.change === change && selected.attempt === attempt;
  useEffect(() => {
    if (isKept || !visible || !eligible || !target || !workspace || answered)
      return;
    let active = true;
    void attachments.preview(workspace, target).then(
      (info) => {
        if (!active) return;
        const identity = { scope, key, uri, change, attempt };
        if (
          info.attachment.locator === locator &&
          info.status === "available" &&
          info.media_type?.startsWith("image/")
        ) {
          setResult({
            ...identity,
            url: attachments.mediaUrl(workspace, target, locator),
          });
        } else setResult(identity);
      },
      (reason: unknown) => {
        if (!active) return;
        setResult((last) => ({
          ...(last?.scope === scope && last.key === key ? last : {}),
          scope,
          key,
          uri,
          change,
          attempt,
          failure: describeFailure(reason, "load the image"),
        }));
      },
    );
    return () => {
      active = false;
    };
  }, [
    isKept,
    visible,
    eligible,
    target,
    workspace,
    scope,
    locator,
    key,
    uri,
    change,
    attempt,
    answered,
  ]);

  const storageFailure =
    candidate && !kept ? availability.failureFor(candidate.id) : undefined;
  const here = candidate && (kept || availability.hereFor(candidate.id));
  return {
    url: here ? (isKept ? retainedUrl : selected?.url) : undefined,
    replacing: Boolean(
      here &&
      !selected &&
      result?.scope === scope &&
      result.uri === uri &&
      result.url,
    ),
    failure:
      link.failure ??
      storageFailure ??
      (isKept ? retained.failure : selected?.failure),
    retry: link.failure
      ? link.retry
      : storageFailure && candidate
        ? () => availability.retryFor(candidate.id)
        : isKept
          ? retained.retry
          : () => setAttempt((count) => count + 1),
  };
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
