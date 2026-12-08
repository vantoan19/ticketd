import { useEffect, useState, type ReactNode } from "react";
import { FileCard } from "@/features/attachments/FileCard";
import { FileIcon } from "@/features/attachments/AttachmentThumbnail";
import { extensionLabel, fileType } from "@/features/attachments/file-words";
import { useNearStill } from "@/features/attachments/attachment-still";
import type { Attachment } from "@/lib/api/attachments";
import { chatImageSource, useChatClient, type ChatAttachment } from "./client";
import type { ChatFileTarget, OpenChatFile } from "./chat-file-tabs";
import "./rich-blocks.css";

function ImageButton({
  name,
  file,
  onOpen,
  children,
}: {
  name: string;
  file: ChatFileTarget;
  onOpen: OpenChatFile;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      aria-label={`Open image ${name}`}
      className="markdown-image"
      onClick={(event) => onOpen(file, event.currentTarget)}
    >
      {children}
    </button>
  );
}

export function ChatWorkspaceImage({
  image,
  onOpen,
}: {
  image: Attachment;
  onOpen: OpenChatFile;
}) {
  const { ref, still } = useNearStill(image, true, "picture");
  const picture = still?.kind === "image" ? still : null;
  const title = image.display_name;
  return (
    <span ref={ref} className="max-w-full">
      <ImageButton
        name={title}
        onOpen={onOpen}
        file={{
          kind: "attachment",
          title,
          target: { id: image.id, initial: image },
        }}
      >
        {picture && (
          <img
            src={picture.url}
            hidden={!picture.loaded}
            alt={title}
            onLoad={picture.onLoad}
            onError={picture.onError}
          />
        )}
        {!picture?.loaded && (
          <span className="inline-flex items-center gap-1.5">
            <FileIcon family="image" />
            {title}
          </span>
        )}
      </ImageButton>
    </span>
  );
}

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
                <span className="rich-media-fallback">{title}</span>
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

/**
 * Renders workspace image attachments: preserves a single-column tile when there
 * is one image, and pairs 2+ consecutive images inside a 2-up `.rich-media-grid`.
 */
export function ChatWorkspaceImages({
  images,
  onOpen,
}: {
  images: Attachment[];
  onOpen: OpenChatFile;
}) {
  if (images.length < 2) {
    return (
      <div className="flex max-w-full flex-col items-end gap-2">
        {images.map((image) => (
          <ChatWorkspaceImage key={image.id} image={image} onOpen={onOpen} />
        ))}
      </div>
    );
  }
  return (
    <div className="rich-media-group">
      <ul className="rich-media-grid" aria-label="Sent images">
        {images.map((image) => (
          <ChatWorkspaceImageCard
            key={image.id}
            image={image}
            onOpen={onOpen}
          />
        ))}
      </ul>
    </div>
  );
}

function isSentProof(file: ChatAttachment): boolean {
  const type = fileType(file.name, file.media_type);
  return (
    type.family === "image" ||
    type.family === "pdf" ||
    file.media_type === "application/pdf"
  );
}

function ChatSentProofCard({
  chatId,
  file,
  onOpen,
}: {
  chatId: string;
  file: ChatAttachment;
  onOpen: OpenChatFile;
}) {
  const client = useChatClient();
  const [picture, setPicture] = useState<string>();
  const [broken, setBroken] = useState(false);
  const { id, name, media_type } = file;
  const raster = /^image\/(?:png|jpeg|gif|webp|bmp)$/.test(media_type);

  useEffect(() => {
    if (!raster) return;
    let active = true;
    void client.attachmentPreview(chatId, id).then(
      (preview) => {
        if (!active || preview.kind !== "image") return;
        const image = chatImageSource.safeParse(preview.src);
        if (image.success) setPicture(image.data);
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [client, chatId, id, raster]);

  const target = { kind: "sent", title: name, file } as const;
  const type = fileType(name, media_type);
  const isPdf = type.family === "pdf" || media_type === "application/pdf";
  const badge = isPdf ? "PDF" : extensionLabel(name) || "IMG";
  const ariaLabel =
    type.family === "image" ? `Open image ${name}` : `Open ${name}`;

  return (
    <li>
      <button
        type="button"
        className="rich-media-card"
        aria-label={ariaLabel}
        onClick={(event) => onOpen(target, event.currentTarget)}
      >
        <div className="media-thumb-stage">
          {picture && !broken ? (
            <img
              className="rich-media-thumb"
              src={picture}
              alt={name}
              loading="lazy"
              onError={() => setBroken(true)}
            />
          ) : (
            <div className="rich-media-tile">
              <FileIcon family={type.family} />
              <span className="rich-media-fallback">
                {isPdf ? "PDF document" : type.word}
              </span>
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
    </li>
  );
}

/**
 * Renders sent attachments: groups 2+ image/PDF proof items into `.rich-media-grid`
 * while keeping single files or non-media attachments as standard `FileCard`s.
 */
export function ChatSentAttachments({
  chatId,
  files,
  onOpen,
}: {
  chatId: string;
  files: ChatAttachment[];
  onOpen: OpenChatFile;
}) {
  const proofs = files.filter(isSentProof);
  const others = files.filter((file) => !isSentProof(file));

  if (proofs.length < 2) {
    return (
      <ul
        className="flex max-w-full flex-wrap justify-end gap-1"
        aria-label="Sent attachments"
      >
        {files.map((file) => (
          <ChatSentAttachment
            key={file.id}
            file={file}
            chatId={chatId}
            onOpen={onOpen}
          />
        ))}
      </ul>
    );
  }

  return (
    <div className="rich-media-group">
      <ul
        className="rich-media-grid"
        aria-label={
          others.length === 0 ? "Sent attachments" : "Sent visual proofs"
        }
      >
        {proofs.map((file) => (
          <ChatSentProofCard
            key={file.id}
            chatId={chatId}
            file={file}
            onOpen={onOpen}
          />
        ))}
      </ul>
      {others.length > 0 && (
        <ul
          className="mt-1 flex max-w-full flex-wrap justify-end gap-1"
          aria-label="Sent attachments"
        >
          {others.map((file) => (
            <ChatSentAttachment
              key={file.id}
              file={file}
              chatId={chatId}
              onOpen={onOpen}
            />
          ))}
        </ul>
      )}
    </div>
  );
}

export function ChatSentAttachment({
  chatId,
  file,
  onOpen,
}: {
  chatId: string;
  file: ChatAttachment;
  onOpen: OpenChatFile;
}) {
  const client = useChatClient();
  const [picture, setPicture] = useState<string>();
  const [broken, setBroken] = useState(false);
  const { id, name, media_type } = file;
  const raster = /^image\/(?:png|jpeg|gif|webp|bmp)$/.test(media_type);
  useEffect(() => {
    if (!raster) return;
    let active = true;
    void client.attachmentPreview(chatId, id).then(
      (preview) => {
        if (!active || preview.kind !== "image") return;
        const image = chatImageSource.safeParse(preview.src);
        if (image.success) setPicture(image.data);
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [client, chatId, id, raster]);
  const target = { kind: "sent", title: name, file } as const;
  const type = fileType(name, media_type);
  return (
    <li className="max-w-full min-w-0">
      {picture && !broken ? (
        <ImageButton name={name} file={target} onOpen={onOpen}>
          <img
            src={picture}
            alt={name}
            loading="lazy"
            onError={() => setBroken(true)}
          />
        </ImageButton>
      ) : (
        <FileCard
          name={name}
          caption={type.word}
          glyph={<FileIcon family={type.family} />}
          label={extensionLabel(name)}
          onOpen={(event) => onOpen(target, event.currentTarget)}
        />
      )}
    </li>
  );
}
