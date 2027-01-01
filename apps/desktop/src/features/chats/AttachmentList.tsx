/** What is attached to a message being written: picture or file, name, remove. */
import { File, RotateCcw, TriangleAlert, X } from "@/lib/icons";
import { IconButton } from "@/components/ui/icon-button";
import { Spinner } from "@/components/ui/spinner";
import { formatSize } from "@/features/attachments/format-size";
import "@/features/chats/chats.css";
import type {
  ChatAttachmentInput,
  ComposerAttachments,
} from "@/features/chats/composer-attachments";
import { MidName } from "@/features/chats/MidName";

function isImage<T extends { state: string }>(
  item: T,
): item is T & { state: "ready"; content: ChatAttachmentInput } {
  return (
    item.state === "ready" &&
    (item as T & { content: ChatAttachmentInput }).content.dataUrl.startsWith(
      "data:image/",
    )
  );
}

/** "PDF · 96 KB": the kind its name says and the size of what will be sent. */
function fileFacts({ name, dataUrl }: ChatAttachmentInput, size?: number) {
  const dot = name.lastIndexOf(".");
  const data = dataUrl.slice(dataUrl.indexOf(",") + 1);
  const bytes = size ?? Math.floor((data.replace(/=+$/, "").length * 3) / 4);
  return [
    ...(dot > 0 ? [name.slice(dot + 1).toUpperCase()] : []),
    formatSize(bytes),
  ].join(" · ");
}

export function AttachmentList({
  items,
  busy,
  onRetry,
  onRemove,
}: {
  items: ReturnType<ComposerAttachments["snapshot"]>;
  /** The message is on its way. */
  busy: boolean;
  onRetry: (id: number) => void;
  onRemove: (id: number) => void;
}) {
  if (!items.length) return null;
  return (
    <ul className="chat-attachments" aria-label="Message attachments">
      {items.map((item) => (
        <li
          key={item.id}
          data-image={isImage(item) ? "" : undefined}
          data-failed={item.state === "failed" ? "" : undefined}
        >
          {isImage(item) ? (
            <img src={item.content.dataUrl} alt={item.name} />
          ) : item.state === "capturing" ? (
            <Spinner size={16} aria-hidden />
          ) : item.state === "failed" ? (
            <TriangleAlert aria-hidden />
          ) : (
            <File aria-hidden />
          )}
          <span className="chat-attached">
            <MidName name={item.name} className="chat-attached-name" />
            <small>
              {item.state === "capturing" && (
                <span role="status">
                  {item.size === undefined
                    ? "Reading…"
                    : `Reading ${formatSize(item.size)}…`}
                </span>
              )}
              {item.state === "failed" && (
                <span role="alert">{item.error}</span>
              )}
              {item.state === "failed" &&
                !item.source &&
                !item.overLimit &&
                (item.dropped
                  ? " Drop the file again to retry."
                  : " Paste the screenshot again to retry.")}
              {item.state === "ready" && fileFacts(item.content, item.size)}
            </small>
          </span>
          {item.state === "failed" && item.source && !item.overLimit && (
            <IconButton
              type="button"
              variant="ghost"
              size="icon-compact"
              label={`Retry ${item.name}`}
              disabled={busy}
              onClick={() => onRetry(item.id)}
            >
              <RotateCcw aria-hidden />
            </IconButton>
          )}
          <IconButton
            type="button"
            variant="ghost"
            size="icon-compact"
            label={`Remove ${item.name}`}
            disabled={busy}
            onClick={() => onRemove(item.id)}
          >
            <X aria-hidden />
          </IconButton>
        </li>
      ))}
    </ul>
  );
}
