import { LinkedArtifactCard } from "@/features/artifacts/chat/LinkedArtifactCard";
import { useReadMany } from "@/lib/workspace-reads";
import { attachmentLinkRead } from "@/lib/workspace-reads/attachment-reads";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type MouseEvent,
  type ReactNode,
} from "react";
import { FailureCaption } from "@/components/ui/failure-alert";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import { useNearStill } from "@/features/attachments/attachment-still";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import { FileIcon } from "@/features/attachments/AttachmentThumbnail";
import { extensionLabel, fileType } from "@/features/attachments/file-words";
import { AttachmentCardLink } from "@/features/markdown/AttachmentCardLink";
import { AttachmentImage as InlineAttachmentImage } from "@/features/markdown/InlineImage";
import { LocalFileLinks } from "@/features/markdown/local-file-links";
import {
  MarkdownDocument,
  type FileLineOpenHandler,
  type MarkdownProofItem,
} from "@/features/markdown/MarkdownDocument";
import { TicketNavigation } from "@/features/tickets/navigation";
import {
  OpenMarkdownWebLink,
  WebLinkAgentContext,
} from "@/features/tabs/web-link-routing";
import {
  useAvailability,
  type ThumbnailAvailability,
} from "@/features/sync-review/availability";
import { attachments, type Attachment } from "@/lib/api/attachments";
import { githubPullRequestFromLink } from "@/lib/api/github-pull-requests";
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
  storage,
  linkFailure,
  onRetryLink,
}: {
  uri: string;
  attachment: ResolvedAttachment | null | undefined;
  label: string | undefined;
  image?: boolean;
  onOpen: OpenChatFile;
  storage: ThumbnailAvailability;
  linkFailure: FailureDescription | undefined;
  onRetryLink: () => void;
}) {
  const kept = attachment?.kept_version;
  const { ref, still } = useNearStill(
    attachment && kept
      ? { ...attachment, id: `${attachment.id}~${kept.id}` }
      : (attachment ?? undefined),
    "picture-or-pdf",
    storage,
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
      {linkFailure && (
        <FailureCaption
          failure={linkFailure}
          onRetry={onRetryLink}
          showSentence
        />
      )}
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
  const resolved = useReadMany(
    attachmentLinkRead,
    proofs.flatMap((item) => {
      if (item.kind === "attachment") return [item.uri];
      if (item.kind === "image" && item.src.startsWith("ticketd://attachment/"))
        return [item.src];
      return [];
    }),
  );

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
    const found = resolved.value(item.uri);
    const isMedia = found
      ? isMediaOrPdfAttachment(found)
      : isHintedMediaLabel(item.label, item.uri);
    if (isMedia) {
      mediaProofs.push(item);
    } else {
      nonMediaAttachments.push(item);
    }
  }

  const availability = useAvailability(
    mediaProofs.length < 2
      ? []
      : mediaProofs.flatMap((item) => {
          const uri =
            item.kind === "attachment"
              ? item.uri
              : item.kind === "image"
                ? item.src
                : undefined;
          const file = uri ? resolved.value(uri) : undefined;
          return file && file.kind === "local_snapshot" && !file.kept_version
            ? [file.id]
            : [];
        }),
  );
  function proofRead(uri: string) {
    const attachment = resolved.value(uri);
    const storage =
      attachment && !attachment.kept_version
        ? availability.thumbnailFor(attachment.id)
        : { available: true, current: true };
    return {
      attachment,
      storage: {
        ...storage,
        current: storage.current && resolved.current(uri),
      },
      linkFailure: resolved.failure(uri),
      onRetryLink: () => void resolved.retry(uri),
    };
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

  const storageFailure = availability.failedRead();
  return (
    <>
      <div className="rich-media-group">
        {storageFailure && <FailureCaption showSentence {...storageFailure} />}
        <ul className="rich-media-grid">
          {mediaProofs.map((item, index) => {
            if (item.kind === "image") {
              if (item.src.startsWith("ticketd://attachment/")) {
                return (
                  <AttachedProofCard
                    key={`${item.src}-${index}`}
                    uri={item.src}
                    {...proofRead(item.src)}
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
                {...proofRead(item.uri)}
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

const artifactCard = (uri: string, link: ReactNode) => (
  <LinkedArtifactCard uri={uri}>{link}</LinkedArtifactCard>
);

function pathFromLink(href: string) {
  if (href.startsWith("#")) return null;
  if (/^file:\/\/\//i.test(href)) {
    const path = localChatImagePath(href.slice(7));
    return path?.match(/^\/[a-z]:[/\\]/i) ? path.slice(1) : path;
  }
  if (/^file:\/\/[^/]/i.test(href)) {
    const share = localChatImagePath(href.slice(7));
    return share ? `//${share}` : null;
  }
  return localChatImagePath(href);
}

export function ChatMarkdown({
  chatId,
  folder,
  source,
  chunkStarts,
  artifactCards,
  onOpen,
}: {
  chatId: string;
  folder: string;
  source: string;
  chunkStarts?: readonly number[] | undefined;
  artifactCards?: boolean | undefined;
  onOpen: OpenChatFile;
}) {
  const client = useChatClient();
  const fileLinks = useMemo(() => {
    const checks = new Map<string, Promise<boolean | "ask">>();
    return {
      pathFromLink,
      check(path: string) {
        if (path.startsWith("//") || path.startsWith("\\\\"))
          return Promise.resolve("ask" as const);
        if (!folder) return Promise.resolve(false);
        const cached = checks.get(path);
        if (cached) return cached;
        // Keep passive lookups bounded even for an answer listing thousands of paths.
        if (checks.size >= 64) return Promise.resolve(false);
        const check = client.hasLocalFile(chatId, path).catch(() => false);
        checks.set(path, check);
        return check;
      },
    };
  }, [client, chatId, folder]);
  const openTicket = useContext(TicketNavigation);
  const sendToChat = useContext(ChatSendToChatContext);
  const { links, trashed } = useContext(SentLinksContext);
  const { open: openWorkspaceFile, linkedFiles = linkedMessageFiles } =
    useContext(ChatFilesContext);
  const openMessageFile = useCallback<OpenChatFile>(
    (target, opener) => {
      const messageFiles = [...linkedFiles(source).values()];
      if (messageFiles.length > 1) onOpen(target, opener, messageFiles);
      else onOpen(target, opener);
    },
    [linkedFiles, onOpen, source],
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
    (path, line, opener, event) =>
      openFileLineTarget(path, line, onOpen, opener, event),
    [onOpen],
  );
  const openWebLink = useCallback(
    (href: string, event: MouseEvent<HTMLAnchorElement>) => {
      if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey)
        return false;
      const request = githubPullRequestFromLink(href);
      if (!request) return false;
      onOpen(
        { kind: "pull-request", request, title: `PR #${request.number}` },
        event.currentTarget,
      );
      return true;
    },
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
          projectStatus={linked?.project_status}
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
      <LocalFileLinks.Provider value={fileLinks}>
        <OpenMarkdownWebLink value={openWebLink}>
          <MarkdownDocument
            source={source}
            chunkStarts={chunkStarts}
            renderArtifactCard={artifactCards ? artifactCard : undefined}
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
        </OpenMarkdownWebLink>
      </LocalFileLinks.Provider>
    </AttachmentOpenInPane>
  );
}

/** Shared by response, progress and reasoning parts in both conversation routes. */
export function TranscriptMarkdown({
  source,
  chunkStarts,
  artifactCards,
}: {
  source: string;
  chunkStarts?: readonly number[] | undefined;
  /** Show pinned Artifact links standing alone as cards. */
  artifactCards?: boolean | undefined;
}) {
  const { chatId, folderPath, preview } = useContext(ChatFilesContext);
  const content =
    !chatId || !preview ? (
      <MarkdownDocument
        source={source}
        chunkStarts={chunkStarts}
        titledCallouts
      />
    ) : (
      <ChatMarkdown
        chatId={chatId}
        folder={folderPath ?? ""}
        source={source}
        chunkStarts={chunkStarts}
        artifactCards={artifactCards}
        onOpen={preview}
      />
    );
  return <WebLinkAgentContext value={true}>{content}</WebLinkAgentContext>;
}
