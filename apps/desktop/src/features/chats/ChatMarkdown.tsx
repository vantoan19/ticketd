import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import { useNearStill } from "@/features/attachments/attachment-still";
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
import { useWorkspaceChange } from "@/lib/workspace-change";
import { chatImageSource, useChatClient, type LinkedRecord } from "./client";
import {
  ChatFilesContext,
  SentLinksContext,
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

  if (!path) return null;
  const title = path.split(/[/\\]/).at(-1) || path;
  const label = alt || title;
  const ext = extensionLabel(title);
  const badge = ext === "FILE" ? "IMG" : ext;

  return (
    <li>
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
  onOpen,
}: {
  uri: string;
  attachment: ResolvedAttachment;
  label: string | undefined;
  onOpen: OpenChatFile;
}) {
  const kept = attachment.kept_version;
  const currentLocal = !kept && attachment.kind === "local_snapshot";
  const availability = useAvailability(currentLocal ? [attachment.id] : []);
  const storage = currentLocal ? availability.of(attachment.id) : undefined;
  const here =
    !availability.known ||
    storage === undefined ||
    storage.state === "downloaded";
  const { ref, still } = useNearStill(
    kept ? { ...attachment, id: `${attachment.id}~${kept.id}` } : attachment,
    here,
    "picture-or-pdf",
  );
  const title = label || attachment.display_name;
  const meta = fileType(attachment.original_filename);
  const badge =
    meta.family === "pdf"
      ? "PDF"
      : extensionLabel(attachment.original_filename) || "IMG";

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
                title: label ?? attachment.display_name,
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
                <FileIcon family={meta.family} />
                <span className="rich-media-fallback">{meta.word}</span>
              </div>
            )}
          </div>
          <div className="rich-media-meta">
            <div className="rich-media-meta-row">
              <span className="rich-media-title">{title}</span>
              <span className="rich-media-badge">{badge}</span>
            </div>
            {label && label !== attachment.display_name && (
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
  const [resolved, setResolved] = useState<
    Record<string, ResolvedAttachment | null>
  >({});
  const fetchedUrisRef = useRef(new Map<string, number>());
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
    const uris = uriKey
      .split("\0")
      .filter((uri) => fetchedUrisRef.current.get(uri) !== change);
    if (!uris.length) return;
    let active = true;
    for (const uri of uris) {
      void attachments.resolve(uri).then(
        (file) => {
          if (!active) return;
          fetchedUrisRef.current.set(uri, change);
          setResolved((prev) => ({ ...prev, [uri]: file }));
        },
        () => {
          if (!active) return;
          fetchedUrisRef.current.set(uri, change);
          setResolved((prev) => ({ ...prev, [uri]: null }));
        },
      );
    }
    return () => {
      active = false;
    };
  }, [uriKey, change]);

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
    const found = resolved[item.uri];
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
      <>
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
      </>
    );
  }

  return (
    <>
      <div className="rich-media-group">
        <ul className="rich-media-grid">
          {mediaProofs.map((item, index) => {
            if (item.kind === "image") {
              if (item.src.startsWith("ticketd://attachment/")) {
                const found = resolved[item.src];
                if (found) {
                  return (
                    <AttachedProofCard
                      key={`${item.src}-${index}`}
                      uri={item.src}
                      attachment={found}
                      label={item.alt || undefined}
                      onOpen={onOpen}
                    />
                  );
                }
                const title = item.alt || "Attachment image";
                return (
                  <li key={`${item.src}-${index}`}>
                    <button
                      type="button"
                      className="rich-media-card"
                      aria-label={`Open ${title}`}
                      onClick={(event) =>
                        onOpen(
                          {
                            kind: "attachment",
                            title,
                            target: { uri: item.src },
                          },
                          event.currentTarget,
                        )
                      }
                    >
                      <div className="media-thumb-stage rich-media-tile">
                        <FileIcon family="image" />
                        <span className="rich-media-fallback">{title}</span>
                      </div>
                      <div className="rich-media-meta">
                        <div className="rich-media-meta-row">
                          <span className="rich-media-title">{title}</span>
                          <span className="rich-media-badge">IMG</span>
                        </div>
                      </div>
                    </button>
                  </li>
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

            const found = resolved[item.uri];
            if (found) {
              return (
                <AttachedProofCard
                  key={`${item.uri}-${index}`}
                  uri={item.uri}
                  attachment={found}
                  label={item.label}
                  onOpen={onOpen}
                />
              );
            }

            const fallbackName = item.label ?? "Attachment";
            const fallbackBadge =
              fileType(fallbackName).family === "pdf" ? "PDF" : "IMG";
            return (
              <li key={`${item.uri}-${index}`}>
                <button
                  type="button"
                  className="rich-media-card"
                  aria-label={`Open ${fallbackName}`}
                  onClick={(event) =>
                    onOpen(
                      {
                        kind: "attachment",
                        title: fallbackName,
                        target: { uri: item.uri },
                      },
                      event.currentTarget,
                    )
                  }
                >
                  <div className="media-thumb-stage rich-media-tile">
                    <FileIcon
                      family={fallbackBadge === "PDF" ? "pdf" : "image"}
                    />
                    <span className="rich-media-fallback">{fallbackName}</span>
                  </div>
                  <div className="rich-media-meta">
                    <div className="rich-media-meta-row">
                      <span className="rich-media-title">{fallbackName}</span>
                      <span className="rich-media-badge">{fallbackBadge}</span>
                    </div>
                  </div>
                </button>
              </li>
            );
          })}
        </ul>
      </div>
      {nonMediaAttachments.map((item, index) => (
        <div key={`${item.uri}-${index}`} data-cards="">
          <AttachmentCardLink uri={item.uri} label={item.label} />
        </div>
      ))}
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
        onOpen={onOpen}
        onOpenWorkspaceFile={openWorkspaceFile}
      />
    ),
    [chatId, folder, onOpen, openWorkspaceFile],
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
