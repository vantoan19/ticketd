import { useCallback, useContext, useEffect, useState } from "react";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import {
  MarkdownDocument,
  type FileLineOpenHandler,
} from "@/features/markdown/MarkdownDocument";
import { chatImageSource, useChatClient } from "./client";
import { ChatFilesContext, localChatImagePath } from "./files";
import type { OpenChatFile } from "./chat-file-tabs";

function LocalChatImage({
  chatId,
  folder,
  source,
  alt,
  onOpen,
}: {
  chatId: string;
  folder: string;
  source: string;
  alt: string;
  onOpen: OpenChatFile;
}) {
  const client = useChatClient();
  const path = localChatImagePath(source);
  const [loaded, setLoaded] = useState<string>();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (!path || !folder) return;
    let active = true;
    void client.readLocalImage(chatId, path).then(
      (src) => {
        const image = chatImageSource.safeParse(src);
        if (active && image.success) setLoaded(image.data);
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [client, chatId, folder, path]);
  if (!path || !loaded || failed) return <span>{path || source || alt}</span>;
  const title = path.split(/[/\\]/).at(-1) || path;
  return (
    <button
      type="button"
      className="markdown-image"
      aria-label={`Open ${alt || title}`}
      onClick={(event) =>
        onOpen({ kind: "image", title, path, src: loaded }, event.currentTarget)
      }
    >
      <img
        src={loaded}
        alt={alt}
        loading="lazy"
        onError={() => setFailed(true)}
      />
    </button>
  );
}

export function ChatMarkdown({
  chatId,
  folder,
  source,
  chunkStarts,
  onOpen,
}: {
  chatId: string;
  folder: string;
  source: string;
  chunkStarts?: readonly number[] | undefined;
  onOpen: OpenChatFile;
}) {
  const openAttachment = useCallback(
    (uri: string, label: string | undefined, opener: HTMLElement) =>
      onOpen(
        { kind: "attachment", title: label || "Attachment", target: { uri } },
        opener,
      ),
    [onOpen],
  );
  const renderImage = useCallback(
    (url: string, alt: string) => (
      <LocalChatImage
        key={JSON.stringify([chatId, folder, url])}
        chatId={chatId}
        folder={folder}
        source={url}
        alt={alt}
        onOpen={onOpen}
      />
    ),
    [chatId, folder, onOpen],
  );
  const openFileLine = useCallback<FileLineOpenHandler>(
    (path, _line, opener) => {
      const title = path.split(/[/\\]/).at(-1) || path;
      onOpen({ kind: "diff", title, path }, opener);
    },
    [onOpen],
  );
  return (
    <AttachmentOpenInPane value={openAttachment}>
      <MarkdownDocument
        source={source}
        chunkStarts={chunkStarts}
        attachmentCards
        renderUnattachedImage={renderImage}
        onOpenFileLine={openFileLine}
      />
    </AttachmentOpenInPane>
  );
}

/** Shared by response, progress and reasoning parts in both conversation routes. */
export function TranscriptMarkdown({
  source,
  chunkStarts,
}: {
  source: string;
  chunkStarts?: readonly number[] | undefined;
}) {
  const { chatId, folderPath, preview } = useContext(ChatFilesContext);
  if (!chatId || !preview)
    return <MarkdownDocument source={source} chunkStarts={chunkStarts} />;
  return (
    <ChatMarkdown
      chatId={chatId}
      folder={folderPath ?? ""}
      source={source}
      chunkStarts={chunkStarts}
      onOpen={preview}
    />
  );
}
