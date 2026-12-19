import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import { useNearStill } from "@/features/attachments/attachment-still";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { FileIcon } from "@/features/attachments/AttachmentThumbnail";
import { extensionLabel, fileType } from "@/features/attachments/file-words";
import { AttachmentCardLink } from "@/features/markdown/AttachmentCardLink";
import { AttachmentImage as InlineAttachmentImage } from "@/features/markdown/InlineImage";
import {
  MarkdownDocument,
  type FileLineOpenHandler,
  type MarkdownProofItem,
} from "@/features/markdown/MarkdownDocument";
import { TicketNavigation } from "@/features/tickets/navigation";
import { useAvailability } from "@/features/sync-review/availability";
import { attachments, type Attachment } from "@/lib/api/attachments";
import { useWorkspaceChange, useWorkspaceScope } from "@/lib/workspace-change";
import { chatImageSource, useChatClient, type LinkedRecord } from "./client";
import {
  ChatFilesContext,
  SentLinksContext,
  linkedMessageFiles,
  localChatImagePath,
} from "./files";
import { openFileLineTarget, type OpenChatFile } from "./chat-file-tabs";
import { WorkspaceEntityCard } from "./WorkspaceEntityCard";
import "./rich-blocks.css";

export type SendToChatHandler = (prompt: string, title?: string) => void;

const ChatSendToChatContext = createContext<SendToChatHandler | undefined>(
  undefined,
);

/**
 * Provides host-confirmed draft population (`draftOf(client, chatId)`) to inline
 * visual cards inside transcript Markdown without ever auto-submitting.
 */
export function ChatSendToChatProvider({
  value,
  children,
}: {
  value: SendToChatHandler | undefined;
  children: ReactNode;
}) {
  return (
    <ChatSendToChatContext.Provider value={value}>
      {children}
    </ChatSendToChatContext.Provider>
  );
}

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
  const [ref, near] = useNearViewport<HTMLSpanElement>();
  const [loaded, setLoaded] = useState<string>();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (!near || !path || !folder) return;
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
  }, [client, chatId, folder, path, near]);
  if (!path) return <span>{source || alt}</span>;
  if (!folder || path.split(/[/\\]/).includes(".."))
    return <span ref={ref}>{path}</span>;
  const title = path.split(/[/\\]/).at(-1) || path;
  return (
    <span ref={ref}>
      <button
        type="button"
        className="markdown-image"
        aria-label={`Open ${alt || title}`}
        onClick={(event) =>
          onOpen(
            {
              kind: "image",
              title,
              path,
              ...(loaded && !failed && { src: loaded }),
            },
            event.currentTarget,
          )
        }
      >
        {loaded && !failed ? (
          <img src={loaded} alt={alt} onError={() => setFailed(true)} />
        ) : (
          <span className="inline-flex items-center gap-1.5">
            <FileIcon family="image" />
            {alt || title}
          </span>
        )}
      </button>
    </span>
  );
}

function LocalProofCard({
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
  const [ref, near] = useNearViewport<HTMLLIElement>();
  const [loaded, setLoaded] = useState<string>();
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (!near || !path || !folder) return;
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
  }, [client, chatId, folder, path, near]);

  if (!path) return null;
  const title = path.split(/[/\\]/).at(-1) || path;
  const label = alt || title;
  const ext = extensionLabel(title);
  const badge = ext === "FILE" ? "IMG" : ext;

  return (
    <li ref={ref}>
      <button
        type="button"
        className="rich-media-card"
        aria-label={`Open ${label}`}
        onClick={(event) =>
          onOpen(
            {
              kind: "image",
              title,
              path,
              ...(loaded !== undefined && { src: loaded }),
            },
            event.currentTarget,
          )
        }
      >
        <div className="media-thumb-stage">
          {loaded && !failed ? (
            <img
              className="rich-media-thumb"
              src={loaded}
              alt={alt}
              loading="lazy"
              onError={() => setFailed(true)}
            />
          ) : (
            <span className="rich-media-fallback">{title}</span>
          )}
        </div>
        <div className="rich-media-meta">
          <div className="rich-media-meta-row">
            <span className="rich-media-title">{label}</span>
            <span className="rich-media-badge">{badge}</span>
          </div>
          {alt && alt !== title && (
            <span className="rich-media-caption">{title}</span>
          )}
        </div>
      </button>
    </li>
  );
}

type ResolvedAttachment = Awaited<ReturnType<typeof attachments.resolve>>;

function AttachedProofCard({
  uri,
  attachment,
  label,
  image = false,
  onOpen,
}: {
  uri: string;
  attachment: ResolvedAttachment | null | undefined;
  label: string | undefined;
  image?: boolean;
  onOpen: OpenChatFile;
}) {
  const kept = attachment?.kept_version;
  const currentLocal =
    attachment && !kept && attachment.kind === "local_snapshot";
  const availability = useAvailability(currentLocal ? [attachment.id] : []);
  const storage = currentLocal ? availability.of(attachment.id) : undefined;
  const here =
    !currentLocal ||
    (availability.knownFor(attachment.id) &&
      (storage === undefined || storage.state === "downloaded"));
  const { ref, still } = useNearStill(
    attachment && kept
      ? { ...attachment, id: `${attachment.id}~${kept.id}` }
      : (attachment ?? undefined),
    here,
    "picture-or-pdf",
  );
  const title =
    label ||
    attachment?.display_name ||
    (image ? "Attachment image" : "Attachment");
  const fileName = attachment?.original_filename || title;
  const meta = fileType(fileName);
  const extension = extensionLabel(fileName);
  const badge = extension === "FILE" ? "IMG" : extension;

  return (
    <li>
      <span ref={ref} className="flex w-full min-w-0">
        <button
          type="button"
          className="rich-media-card"
          aria-label={`Open ${title}`}
          onClick={(event) =>
            onOpen(
              {
                kind: "attachment",
                title,
                target: { uri },
              },
              event.currentTarget,
            )
          }
        >
          <div className="media-thumb-stage">
            {still?.kind === "image" ? (
              <img
                className="rich-media-thumb"
                src={still.url}
                hidden={!still.loaded}
                alt=""
                onLoad={still.onLoad}
                onError={still.onError}
              />
            ) : still?.kind === "pdf" ? (
              <img
                className="rich-media-pdf-still"
                data-paper=""
                src={still.url}
                alt=""
              />
            ) : (
              <div className="rich-media-tile">
                <FileIcon
                  family={
                    attachment || meta.family === "pdf" ? meta.family : "image"
                  }
                />
                <span className="rich-media-fallback">
                  {attachment ? meta.word : title}
                </span>
              </div>
            )}
          </div>
          <div className="rich-media-meta">
            <div className="rich-media-meta-row">
              <span className="rich-media-title">{title}</span>
              <span className="rich-media-badge">{badge}</span>
            </div>
            {label && attachment && label !== attachment.display_name && (
              <span className="rich-media-caption">
                {attachment.display_name}
              </span>
            )}
          </div>
        </button>
      </span>
    </li>
  );
}

function isMediaOrPdfAttachment(attachment: Attachment): boolean {
  const family = fileType(attachment.original_filename).family;
  return family === "image" || family === "pdf";
}

function isHintedMediaLabel(label: string | undefined, uri: string): boolean {
  if (!label) return false;
  const family = fileType(label).family;
  if (family === "image" || family === "pdf") return true;
  const uriFamily = fileType(uri.split(/[?#]/)[0] ?? "").family;
  return uriFamily === "image" || uriFamily === "pdf";
}

function ChatMarkdownProofGroup({
  proofs,
  chatId,
  folder,
  onOpen,
  onOpenWorkspaceFile,
}: {
  proofs: readonly MarkdownProofItem[];
  chatId: string;
  folder: string;
  onOpen: OpenChatFile;
  onOpenWorkspaceFile?: ((path: string) => Promise<void>) | undefined;
}) {
  const change = useWorkspaceChange();
  const scope = useWorkspaceScope();
  const [resolvedFiles, setResolvedFiles] = useState<{
    scope: symbol;
    files: Record<string, ResolvedAttachment | null>;
  }>();
  const resolved =
    resolvedFiles?.scope === scope ? resolvedFiles.files : undefined;
  const fetchedUrisRef = useRef({ scope, uris: new Map<string, number>() });
  const uriKey = [
    ...new Set(
      proofs.flatMap((item) => {
        if (item.kind === "attachment") return [item.uri];
        if (
          item.kind === "image" &&
          item.src.startsWith("ticketd://attachment/")
        ) {
          return [item.src];
        }
        return [];
      }),
    ),
  ].join("\0");

  useEffect(() => {
    if (!uriKey) return;
    if (fetchedUrisRef.current.scope !== scope) {
      fetchedUrisRef.current = { scope, uris: new Map() };
    }
    const fetched = fetchedUrisRef.current.uris;
    const uris = uriKey
      .split("\0")
      .filter((uri) => fetched.get(uri) !== change);
    if (!uris.length) return;
    let active = true;
    for (const uri of uris) {
      function settle(file: ResolvedAttachment | null) {
        if (!active) return;
        fetched.set(uri, change);
        setResolvedFiles((previous) => ({
          scope,
          files: {
            ...(previous?.scope === scope ? previous.files : undefined),
            [uri]: file,
          },
        }));
      }
      void attachments.resolve(uri).then(settle, () => settle(null));
    }
    return () => {
      active = false;
    };
  }, [uriKey, change, scope]);

  const mediaProofs: MarkdownProofItem[] = [];
  const nonMediaAttachments: Extract<
    MarkdownProofItem,
    { kind: "attachment" }
  >[] = [];
  for (const item of proofs) {
    if (item.kind === "image" || item.kind === "pdf") {
      mediaProofs.push(item);
      continue;
    }
    const found = resolved?.[item.uri];
    const isMedia = found
      ? isMediaOrPdfAttachment(found)
      : isHintedMediaLabel(item.label, item.uri);
    if (isMedia) {
      mediaProofs.push(item);
    } else {
      nonMediaAttachments.push(item);
    }
  }

  if (mediaProofs.length < 2) {
    return (
      <div
        className={
          proofs.every((item) => item.kind === "attachment")
            ? "flex flex-wrap gap-2"
            : undefined
        }
      >
        {proofs.map((item, index) => {
          if (item.kind === "image") {
            if (item.src.startsWith("ticketd://attachment/")) {
              return (
                <p key={`${item.src}-${index}`}>
                  <InlineAttachmentImage uri={item.src} alt={item.alt} />
                </p>
              );
            }
            return (
              <p key={`${item.src}-${index}`}>
                <LocalChatImage
                  chatId={chatId}
                  folder={folder}
                  source={item.src}
                  alt={item.alt}
                  onOpen={onOpen}
                />
              </p>
            );
          }
          if (item.kind === "attachment") {
            return (
              <div key={`${item.uri}-${index}`} data-cards="">
                <AttachmentCardLink uri={item.uri} label={item.label} />
              </div>
            );
          }
          const cleanPath = item.href.split(/[?#]/)[0] ?? item.href;
          const path = localChatImagePath(cleanPath) ?? cleanPath;
          const label = item.label || item.href;
          return (
            <p key={`${item.href}-${index}`}>
              {onOpenWorkspaceFile ? (
                <button
                  type="button"
                  className="file-line-chip"
                  onClick={() => {
                    void onOpenWorkspaceFile(path)?.catch(() => {});
                  }}
                >
                  {label}
                </button>
              ) : (
                <span>{label}</span>
              )}
            </p>
          );
        })}
      </div>
    );
  }

  return (
    <>
      <div className="rich-media-group">
        <ul className="rich-media-grid">
          {mediaProofs.map((item, index) => {
            if (item.kind === "image") {
              if (item.src.startsWith("ticketd://attachment/")) {
                return (
                  <AttachedProofCard
                    key={`${item.src}-${index}`}
                    uri={item.src}
                    attachment={resolved?.[item.src]}
                    label={item.alt || undefined}
                    image
                    onOpen={onOpen}
                  />
                );
              }
              return (
                <LocalProofCard
                  key={`${item.src}-${index}`}
                  chatId={chatId}
                  folder={folder}
                  source={item.src}
                  alt={item.alt}
                  onOpen={onOpen}
                />
              );
            }

            if (item.kind === "pdf") {
              const cleanPath = item.href.split(/[?#]/)[0] ?? item.href;
              const path = localChatImagePath(cleanPath) ?? cleanPath;
              const fileName = path.split(/[/\\]/).at(-1) || path;
              const title = item.label || fileName;
              return (
                <li key={`${item.href}-${index}`}>
                  <button
                    type="button"
                    className="rich-media-card"
                    aria-label={`Open ${title}`}
                    onClick={() => {
                      void onOpenWorkspaceFile?.(path)?.catch(() => {});
                    }}
                  >
                    <div className="media-thumb-stage rich-media-tile">
                      <FileIcon family="pdf" />
                      <span className="rich-media-fallback">PDF document</span>
                    </div>
                    <div className="rich-media-meta">
                      <div className="rich-media-meta-row">
                        <span className="rich-media-title">{title}</span>
                        <span className="rich-media-badge">PDF</span>
                      </div>
                      {item.label && item.label !== fileName && (
                        <span className="rich-media-caption">{fileName}</span>
                      )}
                    </div>
                  </button>
                </li>
              );
            }

            return (
              <AttachedProofCard
                key={`${item.uri}-${index}`}
                uri={item.uri}
                attachment={resolved?.[item.uri]}
                label={item.label}
                onOpen={onOpen}
              />
            );
          })}
        </ul>
      </div>
      {nonMediaAttachments.length > 0 && (
        <div className="flex flex-wrap gap-2">
          {nonMediaAttachments.map((item, index) => (
            <div key={`${item.uri}-${index}`} data-cards="">
              <AttachmentCardLink uri={item.uri} label={item.label} />
            </div>
          ))}
        </div>
      )}
    </>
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
  const openTicket = useContext(TicketNavigation);
  const sendToChat = useContext(ChatSendToChatContext);
  const { links, trashed } = useContext(SentLinksContext);
  const { open: openWorkspaceFile } = useContext(ChatFilesContext);
  const messageFiles = useMemo(
    () => [...linkedMessageFiles(source).values()],
    [source],
  );
  const openMessageFile = useCallback<OpenChatFile>(
    (target, opener) => {
      if (messageFiles.length > 1) onOpen(target, opener, messageFiles);
      else onOpen(target, opener);
    },
    [onOpen, messageFiles],
  );

  const openAttachment = useCallback(
    (uri: string, label: string | undefined, opener: HTMLElement) =>
      openMessageFile(
        { kind: "attachment", title: label || "Attachment", target: { uri } },
        opener,
      ),
    [openMessageFile],
  );
  const renderImage = useCallback(
    (url: string, alt: string) => (
      <LocalChatImage
        key={JSON.stringify([chatId, folder, url])}
        chatId={chatId}
        folder={folder}
        source={url}
        alt={alt}
        onOpen={openMessageFile}
      />
    ),
    [chatId, folder, openMessageFile],
  );
  const openFileLine = useCallback<FileLineOpenHandler>(
    (path, line, opener) => openFileLineTarget(path, line, onOpen, opener),
    [onOpen],
  );
  const renderTicketCard = useCallback(
    (reference: string, label: string | undefined) => {
      const linked = links.find(
        (entry): entry is Extract<LinkedRecord, { kind: "ticket" }> =>
          entry.kind === "ticket" && entry.reference === reference,
      );
      const isTrashed = linked ? trashed.includes(linked.id) : false;
      const resolvedTitle = label ?? linked?.title;
      return (
        <WorkspaceEntityCard
          reference={reference}
          {...(resolvedTitle !== undefined && { title: resolvedTitle })}
          {...(linked?.status !== undefined && { status: linked.status })}
          {...(isTrashed && { gone: "trashed" })}
          {...(openTicket && { onOpen: openTicket })}
        />
      );
    },
    [links, trashed, openTicket],
  );
  const renderProofGroup = useCallback(
    (proofs: readonly MarkdownProofItem[]) => (
      <ChatMarkdownProofGroup
        proofs={proofs}
        chatId={chatId}
        folder={folder}
        onOpen={openMessageFile}
        onOpenWorkspaceFile={openWorkspaceFile}
      />
    ),
    [chatId, folder, openMessageFile, openWorkspaceFile],
  );

  return (
    <AttachmentOpenInPane value={openAttachment}>
      <MarkdownDocument
        source={source}
        chunkStarts={chunkStarts}
        attachmentCards
        entityCards
        titledCallouts
        richMedia
        select={openTicket ?? undefined}
        renderUnattachedImage={renderImage}
        renderTicketCard={renderTicketCard}
        renderProofGroup={renderProofGroup}
        onSendToChat={sendToChat}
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
    return (
      <MarkdownDocument
        source={source}
        chunkStarts={chunkStarts}
        titledCallouts
      />
    );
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
