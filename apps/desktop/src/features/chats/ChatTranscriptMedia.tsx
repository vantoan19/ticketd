import { useEffect, useState } from "react";
import {
  FileCard,
  FileCardExcerpt,
  ReportCardStill,
} from "@/features/attachments/FileCard";
import { prepareReport } from "@/features/attachments/html-report";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { FileIcon } from "@/features/attachments/AttachmentThumbnail";
import { extensionLabel, fileType } from "@/features/attachments/file-words";
import {
  drawPdfStill,
  scheduleStillRead,
  useNearStill,
} from "@/features/attachments/attachment-still";
import type { Attachment } from "@/lib/api/attachments";
import { chatImageSource, useChatClient, type ChatAttachment } from "./client";
import type { OpenChatFile } from "./chat-file-tabs";
import "./rich-blocks.css";

function ChatWorkspaceImageCard({
  image,
  onOpen,
}: {
  image: Attachment;
  onOpen: OpenChatFile;
}) {
  const { ref, still } = useNearStill(image, true, "picture");
  const picture = still?.kind === "image" ? still : null;
  const title = image.display_name;
  const ext = extensionLabel(image.original_filename);
  const badge = ext === "FILE" ? "IMG" : ext;

  return (
    <li>
      <span ref={ref} className="flex w-full min-w-0">
        <button
          type="button"
          className="rich-media-card"
          aria-label={`Open image ${title}`}
          onClick={(event) =>
            onOpen(
              {
                kind: "attachment",
                title,
                target: { id: image.id, initial: image },
              },
              event.currentTarget,
            )
          }
        >
          <div className="media-thumb-stage">
            {picture && (
              <img
                className="rich-media-thumb"
                src={picture.url}
                hidden={!picture.loaded}
                alt={title}
                onLoad={picture.onLoad}
                onError={picture.onError}
              />
            )}
            {!picture?.loaded && (
              <div className="rich-media-tile">
                <FileIcon family="image" />
              </div>
            )}
          </div>
          <div className="rich-media-meta">
            <div className="rich-media-meta-row">
              <span className="rich-media-title">{title}</span>
              <span className="rich-media-badge">{badge}</span>
            </div>
          </div>
        </button>
      </span>
    </li>
  );
}

export function ChatWorkspaceImages({
  images,
  onOpen,
}: {
  images: Attachment[];
  onOpen: OpenChatFile;
}) {
  const grid = images.length > 1;
  const list = (
    <ul
      className={grid ? "rich-media-grid" : "w-full max-w-44"}
      aria-label="Sent images"
    >
      {images.map((image) => (
        <ChatWorkspaceImageCard key={image.id} image={image} onOpen={onOpen} />
      ))}
    </ul>
  );
  return grid ? <div className="rich-media-group">{list}</div> : list;
}

function isSentProof(file: ChatAttachment): boolean {
  const type = fileType(file.name, file.media_type);
  return (
    type.family === "image" ||
    type.family === "pdf" ||
    file.media_type === "application/pdf"
  );
}

type SentStill =
  | { kind: "image" | "pdf"; url: string }
  | { kind: "html" | "text"; text: string };

function ChatSentAttachment({
  chatId,
  file,
  onOpen,
  proof = false,
}: {
  chatId: string;
  file: ChatAttachment;
  onOpen: OpenChatFile;
  proof?: boolean;
}) {
  const client = useChatClient();
  const [ref, near] = useNearViewport<HTMLLIElement>();
  const type = fileType(file.name, file.media_type);
  const canPreview =
    isSentProof(file) ||
    file.media_type.startsWith("text/") ||
    (type.family === "file" &&
      file.media_type === "application/octet-stream") ||
    ["text", "code", "table"].includes(type.family);
  const [still, setStill] = useState<SentStill | null>(null);
  const [broken, setBroken] = useState<string>();
  useEffect(() => {
    if (!near || !canPreview) return;
    const controller = new AbortController();
    const { signal } = controller;
    void scheduleStillRead(
      async () => {
        const preview = await client.attachmentPreview(chatId, file.id);
        if (signal.aborted) return;
        switch (preview.kind) {
          case "image": {
            const source = chatImageSource.safeParse(preview.src);
            if (source.success) setStill({ kind: "image", url: source.data });
            break;
          }
          case "svg":
            setStill({
              kind: "image",
              url: `data:image/svg+xml;charset=utf-8,${encodeURIComponent(preview.text)}`,
            });
            break;
          case "pdf": {
            const page = await drawPdfStill(preview.bytes, signal);
            if (!signal.aborted) setStill({ kind: "pdf", url: page.url });
            break;
          }
          case "html": {
            const report = prepareReport(preview.text);
            if (!report.unusable)
              setStill({ kind: "html", text: report.srcdoc });
            break;
          }
          case "text":
            setStill({
              kind: "text",
              text: preview.text.trimStart().slice(0, 401),
            });
            break;
          case "unsupported":
            break;
        }
      },
      () => signal.aborted,
    ).catch(() => {});
    return () => {
      controller.abort();
    };
  }, [client, chatId, file.id, near, canPreview]);

  const { name } = file;
  const target = { kind: "sent", title: name, file } as const;
  const pdf = type.family === "pdf" || file.media_type === "application/pdf";
  const extension = extensionLabel(name);
  const badge = pdf
    ? "PDF"
    : extension === "FILE" && isSentProof(file)
      ? "IMG"
      : extension;
  const picture =
    still && "url" in still && still.url !== broken ? still : null;
  const image = picture && (
    <img
      className={
        proof
          ? picture.kind === "pdf"
            ? "rich-media-pdf-still"
            : "rich-media-thumb"
          : "file-card-still"
      }
      data-paper={picture.kind === "pdf" ? "" : undefined}
      src={picture.url}
      alt=""
      onError={() => setBroken(picture.url)}
    />
  );

  return (
    <li ref={ref} className="max-w-full min-w-0">
      {proof ? (
        <button
          type="button"
          className="rich-media-card"
          aria-label={pdf ? `Open ${name}` : `Open image ${name}`}
          onClick={(event) => onOpen(target, event.currentTarget)}
        >
          <div className="media-thumb-stage">
            {image ?? (
              <div className="rich-media-tile">
                <FileIcon family={type.family} />
              </div>
            )}
          </div>
          <div className="rich-media-meta">
            <div className="rich-media-meta-row">
              <span className="rich-media-title">{name}</span>
              <span className="rich-media-badge">{badge}</span>
            </div>
          </div>
        </button>
      ) : (
        <FileCard
          name={name}
          caption={pdf ? "PDF" : type.word}
          glyph={<FileIcon family={type.family} />}
          label={badge}
          still={
            still?.kind === "html" ? (
              <ReportCardStill srcdoc={still.text} />
            ) : still?.kind === "text" ? (
              <FileCardExcerpt text={still.text} />
            ) : (
              image
            )
          }
          onOpen={(event) => onOpen(target, event.currentTarget)}
        />
      )}
    </li>
  );
}

/** Group visual proofs when they make up the whole sent file list. */
export function ChatSentAttachments({
  chatId,
  files,
  onOpen,
}: {
  chatId: string;
  files: ChatAttachment[];
  onOpen: OpenChatFile;
}) {
  const proofs = files.length >= 2 && files.every(isSentProof);
  const list = (
    <ul
      className={
        proofs
          ? "rich-media-grid"
          : "flex max-w-full flex-wrap justify-end gap-2"
      }
      aria-label="Sent attachments"
    >
      {files.map((file) => (
        <ChatSentAttachment
          key={`${chatId}/${file.id}`}
          chatId={chatId}
          file={file}
          onOpen={onOpen}
          proof={proofs}
        />
      ))}
    </ul>
  );
  return proofs ? <div className="rich-media-group">{list}</div> : list;
}
