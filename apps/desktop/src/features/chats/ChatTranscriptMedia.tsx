import { useEffect, useState, type ReactNode } from "react";
import { FileCard } from "@/features/attachments/FileCard";
import { FileIcon } from "@/features/attachments/AttachmentThumbnail";
import { extensionLabel, fileType } from "@/features/attachments/file-words";
import { useNearStill } from "@/features/attachments/attachment-still";
import type { Attachment } from "@/lib/api/attachments";
import { chatImageSource, useChatClient, type ChatAttachment } from "./client";
import type { ChatFileTarget, OpenChatFile } from "./chat-file-tabs";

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
