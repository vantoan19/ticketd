import {
  Children,
  cloneElement,
  Fragment,
  isValidElement,
  memo,
  createContext,
  createElement,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  useRef,
  useLayoutEffect,
  useId,
  type ComponentProps,
  type ReactNode,
} from "react";
import "./markdown-document.css";
import "../chats/rich-blocks.css";
import ReactMarkdown, {
  defaultUrlTransform,
  type Components,
  type ExtraProps,
  type UrlTransform,
} from "react-markdown";
import remarkGfm from "remark-gfm";
import type { Position } from "unist";
import type { Pluggable } from "unified";
import {
  blockRanges,
  changedMarks,
  type MarkdownBlockRange,
} from "./block-ranges";
import {
  ArtifactNavigation,
  DocumentNavigation,
  PlanNavigation,
  WhiteboardNavigation,
} from "@/features/documents/navigation";
import { documents } from "@/features/documents/api";
import { lookupDocumentTrashed } from "./trashed-document-cache";
import {
  isHttpWebUrl,
  OpenMarkdownWebLink,
  useWebLinkNavigation,
} from "@/features/tabs/web-link-routing";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";
import { useChatRequests } from "@/features/chats/use-chats";
import { writeClipboard } from "@/lib/clipboard";
import { useStatusLine } from "@/components/ui/use-status-line";
import { RecordLink } from "@/components/ui/record-link";
import {
  ExternalLinkMenu,
  RecordChipMenu,
} from "@/components/ui/record-link-menu";
import { SyntaxCode } from "./SyntaxCode";
import { LocalFileLinks } from "./local-file-links";
import { codeLanguageLabel } from "./code-language";
import { boldOnly } from "./bold-only";
import { htmlAsText } from "./html-as-text";
import { chunkFade } from "./chunk-fade";
import { MermaidDiagram } from "./MermaidDiagram";
import { AttachmentLink } from "@/features/attachments/AttachmentLink";
import { AttachmentCardLink } from "./AttachmentCardLink";
import { cardGaps, cardLinks } from "./attachment-cards";
import {
  attachmentOrder,
  type PlaceMention,
  type PlaceMentions,
} from "./attachment-order";
import { AttachmentPlace } from "@/features/attachments/attachment-place";
import { CopyButton } from "@/components/ui/copy-button";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { AttachmentImage as InlineAttachmentImage } from "./InlineImage";
import { InlineImageLink } from "./inline-image-link";
import { BlockHeader } from "./BlockHeader";
import { FileIcon } from "@/features/attachments/AttachmentThumbnail";
import { extensionLabel, fileType } from "@/features/attachments/file-words";
import { InlineVisualCard } from "@/features/chats/InlineVisualCard";
import { WorkspaceEntityCard } from "@/features/chats/WorkspaceEntityCard";
import { localChatImagePath } from "@/features/chats/files";
import type { OutlineHeading } from "./outline";
import type { ReferenceReplacement } from "@/features/attachments/AttachmentPreview";
import { attachments, type Attachment } from "@/lib/api/attachments";
import { useDraftRecovery } from "@/lib/draft-recovery-context";
import { TicketReference } from "@/features/tickets/TicketMarkdown";
import { references } from "@/features/tickets/ticket-references";
import {
  MENTION_BLOCKS,
  isMentionBlock,
  type MentionSpan,
  type PositionedNode,
} from "@/features/tickets/mention-passage";

const MarkdownSource = createContext("");
export type FileLineOpenHandler = (
  path: string,
  line: number | undefined,
  opener: HTMLElement,
  activation?: MouseEvent,
) => void;
const FileLineOpener = createContext<FileLineOpenHandler | null>(null);

const FILE_LINE_PATTERN =
  /(?:https?:\/\/|ticketd:\/\/|file:\/\/)\S+|((?:[\w.~@-]+\/)+[\w.-]+|[\w.-]+\.[A-Za-z][A-Za-z0-9]{0,9}):(\d+(?::\d+)?(?:-\d+)?)(?=$|[\s)\].,;!?'"”’])/g;
const FILE_PATH_PATTERN =
  /(?:[a-z][\w+.-]*:\/\/)\S+|((?:[a-z]:[/\\]|\/)?(?:[\w.~@-]+[/\\])*[\w.-]+\.[A-Za-z][A-Za-z0-9]{0,9})(?::(\d+(?::\d+)?(?:-\d+)?))?(?=$|[\s)\].,;!?'"”’])/gi;

type FileLineRun =
  { text: string } | { text: string; path: string; line?: number };

function splitFileLineRuns(text: string, includeNames = false): FileLineRun[] {
  const runs: FileLineRun[] = [];
  let cursor = 0;
  for (const match of text.matchAll(
    includeNames ? FILE_PATH_PATTERN : FILE_LINE_PATTERN,
  )) {
    const start = match.index ?? 0;
    const raw = match[0];
    const path = match[1];
    const lineSpec = match[2];
    const prev = start > 0 ? (text[start - 1] ?? "") : "";
    const validBoundary = start === 0 || /[\s(["'’‘,]/.test(prev);
    if (!path || !validBoundary) continue;
    const line =
      lineSpec === undefined ? undefined : Number(lineSpec.split(/[:-]/)[0]);
    if (line !== undefined && (!Number.isSafeInteger(line) || line <= 0))
      continue;
    if (start > cursor) runs.push({ text: text.slice(cursor, start) });
    runs.push({ text: raw, path, ...(line !== undefined && { line }) });
    cursor = start + raw.length;
  }
  if (cursor < text.length) runs.push({ text: text.slice(cursor) });
  return runs;
}

function renderFileLineChip(
  label: string,
  path: string,
  line: number | undefined,
  open: FileLineOpenHandler | null,
  key?: number,
) {
  return (
    <FilePathChip key={key} path={path} line={line} open={open}>
      {label}
    </FilePathChip>
  );
}

function FilePathChip({
  path,
  line,
  open,
  children,
}: {
  path: string;
  line?: number | undefined;
  open: FileLineOpenHandler | null;
  children: ReactNode;
}) {
  const scope = useContext(LocalFileLinks);
  const [checked, setChecked] = useState<{
    scope: typeof scope;
    path: string;
    ask: boolean;
  }>();
  useEffect(() => {
    if (!scope || !open) return;
    let active = true;
    void scope.check(path).then(
      (exists) => {
        if (active && exists)
          setChecked({ scope, path, ask: exists === "ask" });
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [scope, path, open]);
  const current = checked?.scope === scope && checked?.path === path;
  if (open && current && checked.ask) {
    return (
      <>
        {children}{" "}
        <button
          type="button"
          className="file-line-chip max-w-full"
          aria-label={`Open ${path}`}
          onClick={(event) => {
            if (event.nativeEvent.isTrusted)
              open(path, line, event.currentTarget, event.nativeEvent);
          }}
        >
          Open{children !== path && <bdi className="wrap-anywhere">{path}</bdi>}
          …
        </button>
      </>
    );
  }
  return open && (!scope || current) ? (
    <button
      type="button"
      className="file-line-chip"
      onClick={(event) => {
        if (scope || !event.nativeEvent.isTrusted)
          open(path, line, event.currentTarget);
        else open(path, line, event.currentTarget, event.nativeEvent);
      }}
    >
      {children}
    </button>
  ) : (
    <code className="file-line-chip">{children}</code>
  );
}

/** Split plain prose into text runs and interactive `file:line` chips. */
export function FileLineText({
  text,
  onOpen,
}: {
  text: string;
  onOpen?: FileLineOpenHandler | undefined;
}) {
  const openFromContext = useContext(FileLineOpener);
  const open = onOpen ?? openFromContext;
  const runs = splitFileLineRuns(text, Boolean(useContext(LocalFileLinks)));
  if (runs.every((run) => !("path" in run))) return <>{text}</>;
  return (
    <>
      {runs.map((run, index) =>
        "path" in run ? (
          renderFileLineChip(run.text, run.path, run.line, open, index)
        ) : (
          <Fragment key={index}>{run.text}</Fragment>
        ),
      )}
    </>
  );
}

function isFileLineRun(
  run: FileLineRun | undefined,
): run is { text: string; path: string; line?: number } {
  return Boolean(run && "path" in run);
}

/** Render an inline code span as a `file:line` chip when its full text is a file location. */
export function InlineCodeChip({
  text,
  onOpen,
}: {
  text: string;
  onOpen?: FileLineOpenHandler | undefined;
}) {
  const openFromContext = useContext(FileLineOpener);
  const open = onOpen ?? openFromContext;
  const runs = splitFileLineRuns(text, Boolean(useContext(LocalFileLinks)));
  const single = runs.length === 1 ? runs[0] : undefined;
  if (isFileLineRun(single) && single.text === text) {
    return renderFileLineChip(text, single.path, single.line, open);
  }
  return <code className="inline-code">{text}</code>;
}

const CALLOUT_MARKER_RE =
  /^\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\](?:[ \t]*\n?|[ \t]+)?/i;
const TitledCallouts = createContext(false);

type CalloutKind = "note" | "tip" | "important" | "warning" | "caution";

const CALLOUT_META: Record<
  CalloutKind,
  { label: string; icon: DesktopIconName }
> = {
  note: { label: "Note", icon: "Info" },
  tip: { label: "Tip", icon: "Lightbulb" },
  important: { label: "Important", icon: "AlertCircle" },
  warning: { label: "Warning", icon: "TriangleAlert" },
  caution: { label: "Caution", icon: "AlertCircle" },
};

function parseCalloutChildren(
  children: ReactNode,
  titled: boolean,
): { kind: CalloutKind; title: string | undefined; body: ReactNode[] } | null {
  const list = Children.toArray(children).filter(
    (node) => typeof node !== "string" || node.trim().length > 0,
  );
  const first = list[0];
  if (!isValidElement<{ children?: ReactNode }>(first)) return null;
  const firstChildren = Children.toArray(first.props.children);
  const head = firstChildren[0];
  if (typeof head !== "string") return null;
  const match = CALLOUT_MARKER_RE.exec(head);
  if (!match?.[1]) return null;
  const kind = match[1].toLowerCase() as CalloutKind;
  const afterMarker = head.slice(match[0].length);
  const titleLine =
    titled && /[ \t]$/.test(match[0])
      ? /^([^\r\n]+)\r?\n/.exec(afterMarker)
      : null;
  const title = titleLine?.[1]?.trim() || undefined;
  const trimmedHead =
    title && titleLine ? afterMarker.slice(titleLine[0].length) : afterMarker;
  const nextFirstChildren = [
    ...(trimmedHead ? [trimmedHead] : []),
    ...firstChildren.slice(1),
  ].filter(
    (node, idx) => !(idx === 0 && isValidElement(node) && node.type === "br"),
  );
  const rest = list.slice(1);
  const hasFirstContent = nextFirstChildren.some((node) =>
    typeof node === "string" ? node.trim().length > 0 : true,
  );
  const body = hasFirstContent
    ? [cloneElement(first, undefined, ...nextFirstChildren), ...rest]
    : rest;
  return { kind, title, body };
}

function decorateFileLineNodes(children: ReactNode): ReactNode {
  return Children.map(children, (child) => {
    if (typeof child === "string") {
      const runs = splitFileLineRuns(child, true);
      return runs.some((run) => "path" in run) ? (
        <FileLineText text={child} />
      ) : (
        child
      );
    }
    if (!isValidElement<{ children?: ReactNode }>(child)) return child;
    if (
      child.type === DocumentLink ||
      child.type === "a" ||
      child.type === "button" ||
      child.type === InlineCode ||
      child.type === "code" ||
      child.type === CodeBlock ||
      child.type === "pre" ||
      child.type === FileLineText ||
      child.type === InlineCodeChip
    ) {
      return child;
    }
    if (child.props.children === undefined) return child;
    return cloneElement(
      child,
      undefined,
      decorateFileLineNodes(child.props.children),
    );
  });
}
const ChangeTaskMarker = createContext<
  ((start: number, end: number, checked: boolean) => Promise<void>) | null
>(null);
const TaskControl = createContext<{ name: string; toggle: () => void } | null>(
  null,
);
/** Saved updates show an attachment link alone on its line as a card. */
const AttachmentCards = createContext(false);
type RenderImage = (source: string, alt: string) => ReactNode;
const UnattachedImage = createContext<RenderImage | undefined>(undefined);
const NOOP_REPLACEMENT = (): ReferenceReplacement | undefined => undefined;
const AttachmentReplacement =
  createContext<
    (node: ExtraProps["node"], uri: string) => ReferenceReplacement | undefined
  >(NOOP_REPLACEMENT);
const remarkPlugins = [remarkGfm, references, htmlAsText, boldOnly];
const urlTransform = (url: string) =>
  url.startsWith("ticketd:") ? url : defaultUrlTransform(url);

/** Keep paths as data for the Chat's resolver, away from the browser's image loader. */
const scopedImageUrl: UrlTransform = (url, key, node) => {
  if (node.tagName === "a" && key === "href") {
    node.properties.dataOriginalHref = url;
  }
  if (
    node.tagName === "img" &&
    key === "src" &&
    !url.startsWith("ticketd://attachment/")
  ) {
    node.properties.dataOriginalSource = url;
    return "";
  }
  return urlTransform(url);
};
/** The passage to mark, and the element that describes it to assistive technology. */
type MentionMark = MentionSpan & { describedBy: string };
const MentionTarget = createContext<MentionMark | null>(null);
/** The outlined headings, by the source offset each starts at: each gets its anchor. */
const HeadingAnchors = createContext<ReadonlyMap<
  number,
  OutlineHeading
> | null>(null);
/** Which sections are folded, and how a heading's chevron changes that. */
export type SectionFolding = {
  folded: ReadonlySet<string>;
  /** Sections shown as their first sentence only, their subsections still on show. */
  introFolded: ReadonlySet<string>;
  toggle: (id: string) => void;
};
const Folding = createContext<SectionFolding | null>(null);
type RenderBlockRange = (start: number, children: ReactNode) => ReactNode;
const BlockRangeRenderer = createContext<RenderBlockRange | null>(null);

export type MarkdownProofItem =
  | { kind: "image"; src: string; alt: string }
  | { kind: "attachment"; uri: string; label: string | undefined }
  | { kind: "pdf"; href: string; label: string | undefined };

type RenderTicketCard = (
  reference: string,
  label: string | undefined,
) => ReactNode;
const TicketCardOptions = createContext<{
  enabled: boolean;
  render?: RenderTicketCard | undefined;
  /** A `ticketd://artifact/` link standing alone; `link` draws where no card can. */
  artifact?: ((uri: string, link: ReactNode) => ReactNode) | undefined;
}>({ enabled: false });

const VisualActions = createContext<{
  onSendToChat?: ((prompt: string, title?: string) => void) | undefined;
  onOpenVisualPreview?: ((source: string, title: string) => void) | undefined;
}>({});

const RichMediaRenderer = createContext<
  ((proofs: readonly MarkdownProofItem[]) => ReactNode) | undefined
>(undefined);

type HastNode = {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, unknown>;
  children?: HastNode[];
  position?: Position;
};

function hastText(node: HastNode): string {
  if (node.type === "text") return node.value ?? "";
  return node.children?.map(hastText).join("") ?? "";
}

function isSafeProofLocalPath(raw: string): boolean {
  const local = localChatImagePath(raw);
  if (!local) return false;
  if (local.split(/[/\\]/).includes("..")) return false;
  return true;
}

function extractProofItemsFromParagraph(
  node: HastNode,
): MarkdownProofItem[] | null {
  if (node.type !== "element" || node.tagName !== "p" || !node.children) {
    return null;
  }
  const items: MarkdownProofItem[] = [];
  for (const child of node.children) {
    if (child.type === "text" && !(child.value ?? "").trim()) continue;
    if (child.type === "element" && child.tagName === "br") continue;
    if (child.type !== "element") return null;

    if (child.tagName === "img") {
      const src =
        typeof child.properties?.dataOriginalSource === "string"
          ? child.properties.dataOriginalSource
          : typeof child.properties?.src === "string"
            ? child.properties.src
            : "";
      if (!src) return null;
      const isValid =
        src.startsWith("ticketd://attachment/") || isSafeProofLocalPath(src);
      if (!isValid) return null;
      const alt =
        typeof child.properties?.alt === "string" ? child.properties.alt : "";
      items.push({ kind: "image", src, alt });
      continue;
    }

    if (child.tagName === "a") {
      const href =
        typeof child.properties?.href === "string" ? child.properties.href : "";
      if (!href) return null;
      const label = hastText(child).trim();
      const displayLabel = label && label !== href ? label : undefined;
      if (href.startsWith("ticketd://attachment/")) {
        items.push({ kind: "attachment", uri: href, label: displayLabel });
        continue;
      }
      const cleanPath = href.split(/[?#]/)[0] ?? "";
      if (isSafeProofLocalPath(href) && fileType(cleanPath).family === "pdf") {
        items.push({ kind: "pdf", href, label: displayLabel });
        continue;
      }
      return null;
    }

    return null;
  }
  return items.length ? items : null;
}

function groupProofBlocks() {
  const walk = (parent: HastNode) => {
    if (!parent.children) return;
    if (
      parent.type === "element" &&
      (parent.tagName === "pre" ||
        parent.tagName === "ul" ||
        parent.tagName === "ol" ||
        parent.tagName === "table")
    ) {
      return;
    }
    for (const child of parent.children) walk(child);

    const next: HastNode[] = [];
    const children = parent.children;
    let i = 0;
    while (i < children.length) {
      const current = children[i];
      if (!current) break;
      const headItems = extractProofItemsFromParagraph(current);
      if (!headItems) {
        next.push(current);
        i += 1;
        continue;
      }

      const collected: MarkdownProofItem[] = [...headItems];
      const consumed: HastNode[] = [current];
      let j = i + 1;
      while (j < children.length) {
        const maybeGap = children[j];
        if (!maybeGap) break;
        if (maybeGap.type === "text" && !(maybeGap.value ?? "").trim()) {
          const afterGap = children[j + 1];
          const more = afterGap
            ? extractProofItemsFromParagraph(afterGap)
            : null;
          if (more && afterGap) {
            collected.push(...more);
            consumed.push(maybeGap, afterGap);
            j += 2;
            continue;
          }
          break;
        }
        const more = extractProofItemsFromParagraph(maybeGap);
        if (more) {
          collected.push(...more);
          consumed.push(maybeGap);
          j += 1;
          continue;
        }
        break;
      }

      if (collected.length >= 2) {
        next.push({
          type: "element",
          tagName: "rich-media-group",
          properties: { dataProofs: JSON.stringify(collected) },
          children: [],
          ...(current.position && { position: current.position }),
        });
        i = j;
      } else {
        next.push(current);
        i += 1;
      }
    }
    parent.children = next;
  };
  return (tree: HastNode) => walk(tree);
}

const TICKET_LINK_PREFIX = "ticketd://ticket/";
const ARTIFACT_LINK_PREFIX = "ticketd://artifact/";

function extractStandaloneTicketLinks(
  node: ExtraProps["node"],
  prefix: string = TICKET_LINK_PREFIX,
): Array<{ reference: string; label: string | undefined }> | null {
  if (!node) return null;
  const links: Array<{ reference: string; label: string | undefined }> = [];
  for (const child of node.children) {
    if (child.type === "text" && child.value.trim() === "") continue;
    if (child.type === "element" && child.tagName === "br") continue;
    const href =
      child.type === "element" && child.tagName === "a"
        ? child.properties.href
        : undefined;
    if (
      child.type !== "element" ||
      typeof href !== "string" ||
      !href.startsWith(prefix)
    ) {
      return null;
    }
    const reference = href.slice(prefix.length);
    if (!reference) return null;
    const label = hastText(child as unknown as HastNode).trim();
    links.push({
      reference,
      label: label && label !== href && label !== reference ? label : undefined,
    });
  }
  return links.length ? links : null;
}

function DefaultRichMediaGroup({
  proofs,
}: {
  proofs: readonly MarkdownProofItem[];
}) {
  const replacement = useContext(AttachmentReplacement);
  return (
    <div className="rich-media-group">
      <ul className="rich-media-grid">
        {proofs.map((item, index) => {
          if (item.kind === "attachment") {
            const label = item.label ?? "Attachment";
            const fileMeta = fileType(label);
            const badge =
              fileMeta.family === "pdf"
                ? "PDF"
                : fileMeta.family === "image"
                  ? extensionLabel(label)
                  : "FILE";
            return (
              <li key={`${item.uri}-${index}`}>
                <div className="rich-media-card" data-cards="">
                  <AttachmentCardLink
                    uri={item.uri}
                    label={item.label}
                    onReplace={replacement(undefined, item.uri)}
                  />
                  <div className="rich-media-meta">
                    <div className="rich-media-meta-row">
                      <span className="rich-media-title">{label}</span>
                      <span className="rich-media-badge">{badge}</span>
                    </div>
                  </div>
                </div>
              </li>
            );
          }

          if (item.kind === "pdf") {
            const cleanPath = item.href.split(/[?#]/)[0] ?? item.href;
            const fileName = cleanPath.split(/[/\\]/).at(-1) || item.href;
            const title = item.label || fileName;
            return (
              <li key={`${item.href}-${index}`}>
                <div className="rich-media-card">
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
                </div>
              </li>
            );
          }

          const cleanPath = item.src.split(/[?#]/)[0] ?? item.src;
          const fileName = cleanPath.split(/[/\\]/).at(-1) || item.src;
          const ext = extensionLabel(cleanPath);
          const badge = ext === "FILE" ? "IMG" : ext;
          const title = item.alt || fileName;
          return (
            <li key={`${item.src}-${index}`}>
              <div className="rich-media-card">
                <div className="media-thumb-stage">
                  {item.src.startsWith("ticketd://attachment/") ? (
                    <InlineAttachmentImage uri={item.src} alt={item.alt} />
                  ) : (
                    <img
                      className="rich-media-thumb"
                      src={item.src}
                      alt={item.alt}
                      loading="lazy"
                    />
                  )}
                </div>
                <div className="rich-media-meta">
                  <div className="rich-media-meta-row">
                    <span className="rich-media-title">{title}</span>
                    <span className="rich-media-badge">{badge}</span>
                  </div>
                  {item.alt && item.alt !== fileName && (
                    <span className="rich-media-caption">{fileName}</span>
                  )}
                </div>
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function RichMediaGroup({ node }: ExtraProps) {
  const customRender = useContext(RichMediaRenderer);
  const raw = node?.properties.dataProofs;
  const proofs = useMemo(() => {
    if (typeof raw !== "string") return [];
    try {
      const parsed = JSON.parse(raw) as unknown;
      return Array.isArray(parsed) ? (parsed as MarkdownProofItem[]) : [];
    } catch {
      return [];
    }
  }, [raw]);
  if (!proofs.length) return null;
  if (customRender) return customRender(proofs);
  return <DefaultRichMediaGroup proofs={proofs} />;
}

function BlockRange({ node, children }: ExtraProps & { children?: ReactNode }) {
  const render = useContext(BlockRangeRenderer);
  const start = node?.properties.dataRangeStart;
  return render && typeof start === "number"
    ? render(start, children)
    : children;
}
const TicketNavigation = createContext<{
  select:
    ((reference: string, options?: RecordClickOptions) => void) | undefined;
  revision: number | undefined;
}>({ select: undefined, revision: undefined });

function documentTrashed(
  id: string,
  revision: number | undefined,
): Promise<boolean> {
  return lookupDocumentTrashed(id, revision, (docId) => documents.show(docId));
}

/** Says so when a linked Document is in the Trash, as a linked ticket does. */
function TrashedMark({
  id,
  revision,
}: {
  id: string;
  revision: number | undefined;
}) {
  const [trashed, setTrashed] = useState(false);
  useEffect(() => {
    let active = true;
    void documentTrashed(id, revision).then((value) => {
      if (active) setTrashed(value);
    });
    return () => {
      active = false;
    };
  }, [id, revision]);
  return trashed ? <> (Trash)</> : null;
}

function hasLinkedAttachmentImage(node: ExtraProps["node"]): boolean {
  if (!node) return false;
  if (node.tagName === "img") {
    const source = node.properties.src;
    return (
      typeof source === "string" && source.startsWith("ticketd://attachment/")
    );
  }
  return node.children.some(
    (child) => child.type === "element" && hasLinkedAttachmentImage(child),
  );
}

type DocumentLinkProps = {
  href?: string | undefined;
  children?: React.ReactNode;
} & ExtraProps;

function DocumentLink(props: DocumentLinkProps) {
  const [notices, setNotices] = useState<HTMLSpanElement | null>(null);
  if (!props.href || !hasLinkedAttachmentImage(props.node)) {
    return <MarkdownLink {...props} />;
  }
  return (
    <>
      <InlineImageLink value={notices}>
        <MarkdownLink {...props} />
      </InlineImageLink>
      <span ref={setNotices} />
    </>
  );
}

function MarkdownLink({ href, children, node }: DocumentLinkProps) {
  const localFiles = useContext(LocalFileLinks);
  const openFile = useContext(FileLineOpener);
  const { select, revision } = useContext(TicketNavigation);
  const openDocument = useContext(DocumentNavigation);
  const openPlan = useContext(PlanNavigation);
  const openBoard = useContext(WhiteboardNavigation);
  const openArtifact = useContext(ArtifactNavigation);
  const { requestChat } = useChatRequests();
  const replacement = useContext(AttachmentReplacement);
  const glyph = useContext(AttachmentCards);
  const localHref = node?.properties.dataOriginalHref;
  const localPath =
    typeof localHref === "string" && localFiles?.pathFromLink(localHref);
  if (localPath && openFile) {
    return (
      <FilePathChip path={localPath} open={openFile}>
        {children}
      </FilePathChip>
    );
  }
  if (href?.startsWith("ticketd://attachment/"))
    return (
      <AttachmentLink
        uri={href}
        onReplace={replacement(node, href)}
        glyph={glyph}
      >
        {children}
      </AttachmentLink>
    );
  if (href?.startsWith("ticketd://chat/")) {
    const id = href.slice("ticketd://chat/".length);
    return (
      <RecordLink
        onClick={() =>
          requestChat({ kind: "open", chatId: id, retention: "active" })
        }
      >
        {children}
      </RecordLink>
    );
  }
  if (href?.startsWith("ticketd://plan/")) {
    const id = href.slice("ticketd://plan/".length);
    const label = nodeText(children).trim();
    return openPlan ? (
      <RecordChipMenu
        label="Plan link actions"
        markdown={`[${label}](${href})`}
        onOpen={() => openPlan(id)}
      >
        <RecordLink
          onClick={(event) => {
            if (isPromoteClick(event)) {
              openPlan(id, {
                promote: true,
                ...(label && { title: label }),
              });
            } else {
              openPlan(id);
            }
          }}
        >
          {children}
        </RecordLink>
      </RecordChipMenu>
    ) : (
      <>{children}</>
    );
  }
  if (href?.startsWith("ticketd://document/")) {
    const id = href.slice("ticketd://document/".length);
    return openDocument ? (
      <RecordChipMenu
        label="Document link actions"
        markdown={`[${nodeText(children)}](${href})`}
        onOpen={() => openDocument(id)}
      >
        <RecordLink onClick={() => openDocument(id)}>
          {children}
          <TrashedMark id={id} revision={revision} />
        </RecordLink>
      </RecordChipMenu>
    ) : (
      <>{children}</>
    );
  }
  const whiteboard = href && /^ticketd:\/\/(board|note)\/(.+)$/.exec(href);
  if (whiteboard) {
    const [, kind, id = ""] = whiteboard;
    const open = () =>
      openBoard?.(kind === "board" ? { board: id } : { note: id });
    return openBoard ? (
      <RecordChipMenu
        label="Whiteboard link actions"
        markdown={`[${nodeText(children)}](${href})`}
        onOpen={open}
      >
        <RecordLink onClick={open}>{children}</RecordLink>
      </RecordChipMenu>
    ) : (
      children
    );
  }
  if (href?.startsWith("ticketd://artifact/"))
    return openArtifact ? (
      <RecordChipMenu
        label="Artifact link actions"
        markdown={`[${nodeText(children)}](${href})`}
        onOpen={() => openArtifact(href)}
      >
        <RecordLink onClick={() => openArtifact(href)}>{children}</RecordLink>
      </RecordChipMenu>
    ) : (
      <>{children}</>
    );
  if (href?.startsWith("ticketd://ticket/"))
    return select ? (
      <TicketReference
        reference={href.slice("ticketd://ticket/".length)}
        select={select}
      />
    ) : (
      <>{children}</>
    );
  if (href?.startsWith("ticketd:"))
    return select ? (
      <TicketReference reference={href.slice(8)} select={select} />
    ) : (
      <>{children}</>
    );
  return href ? (
    <ExternalLink href={href}>{children}</ExternalLink>
  ) : (
    <span>{children}</span>
  );
}

/** The plain text of rendered link children, for a Markdown link copied from them. */
function nodeText(node: ReactNode): string {
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(nodeText).join("");
  if (isValidElement<{ children?: ReactNode }>(node))
    return nodeText(node.props.children);
  return "";
}

/** The host a link points at, for "Couldn't open example.com". */
function linkHost(href: string): string {
  try {
    return new URL(href).host || href;
  } catch {
    return href;
  }
}

/**
 * A link in Markdown, including text written at a source such as GitHub. The app
 * window never navigates: http/https links route through the web link policy
 * (in-app Browser tab, system browser, or link-choice popover), and any other
 * address does nothing, so a link in someone else's text cannot replace the app.
 */
export function ExternalLink({
  href,
  children,
}: {
  href: string;
  children?: React.ReactNode;
}) {
  // A failure is an outcome, not part of the text: it goes to the pane's
  // status line instead of being inserted after the link (detA MK, P8).
  const statusLine = useStatusLine();
  const webLink = useWebLinkNavigation();
  const openWebLink = useContext(OpenMarkdownWebLink);
  const isWeb = isHttpWebUrl(href);
  const reportFailure = () => {
    statusLine.show({
      tone: "error",
      message: `Couldn't open ${linkHost(href)}`,
      action: {
        label: "Copy link",
        run: async () => {
          const failure = await writeClipboard(href);
          if (failure !== null) throw new Error(failure);
        },
      },
    });
  };
  const link = (
    <a
      href={href}
      rel="noreferrer"
      onClick={(event) => {
        if (event.defaultPrevented) return;
        event.preventDefault();
        if (!isWeb) return;
        if (openWebLink?.(href, event)) return;
        webLink.openWebLink(href, { event, onError: reportFailure });
      }}
    >
      {children}
    </a>
  );
  // A link that cannot open (not http/https) has no menu either.
  if (!isWeb) return link;
  if (webLink.canOpenInApp && webLink.browserSupported) {
    return (
      <ExternalLinkMenu
        href={href}
        onOpenInApp={() => webLink.openInApp(href, reportFailure)}
        onOpenExternal={() => webLink.openExternal(href, reportFailure)}
      >
        {link}
      </ExternalLinkMenu>
    );
  }
  return (
    <ExternalLinkMenu
      href={href}
      onOpen={() => webLink.openExternal(href, reportFailure)}
    >
      {link}
    </ExternalLinkMenu>
  );
}

// Use the original fence interior: the Markdown AST normalizes CRLF and adds a
// presentation newline. Container fences use the parser's de-indented content.
function fenceSource(
  document: string,
  node: ExtraProps["node"],
  fallback: string,
) {
  const start = node?.position?.start.offset;
  const end = node?.position?.end.offset;
  if (start === undefined || end === undefined) return fallback;
  const block = document.slice(start, end);
  const opening = /^ {0,3}(`{3,}|~{3,})[^\r\n]*(?:\r\n|\n|\r)/.exec(block);
  if (!opening) return fallback;
  const body = block.slice(opening[0].length);
  const fence = opening[1] ?? "```";
  const closing = new RegExp(
    `^ {0,3}${fence[0]}{${fence.length},}[ \\t]*$`,
    "m",
  ).exec(body);
  return closing ? body.slice(0, closing.index) : body;
}

function InlineCode({ children }: { children?: ReactNode } & ExtraProps) {
  const open = useContext(FileLineOpener);
  const raw =
    typeof children === "string"
      ? children
      : Array.isArray(children) && children.every((c) => typeof c === "string")
        ? children.join("")
        : null;
  if (open && raw !== null) {
    return <InlineCodeChip text={raw} onOpen={open} />;
  }
  return <code>{children}</code>;
}

function CodeBlock({ node }: ExtraProps) {
  const source = useContext(MarkdownSource);
  const { onSendToChat, onOpenVisualPreview } = useContext(VisualActions);
  const code = node?.children[0];
  const language =
    code?.type === "element"
      ? String(code.properties.className ?? "").replace(/^language-/, "")
      : "";
  const text =
    code?.type === "element"
      ? code.children
          .map((child) => (child.type === "text" ? child.value : ""))
          .join("")
      : "";
  const content = fenceSource(source, node, text);
  const langLower = language.toLowerCase();
  if (langLower === "mermaid") return <MermaidDiagram source={content} />;
  if (langLower === "visual" || langLower === "ticketd-visual")
    return (
      <InlineVisualCard
        source={content}
        onSendToChat={onSendToChat}
        onOpenPreview={onOpenVisualPreview}
      />
    );
  return (
    <div className="markdown-code-block">
      <BlockHeader label={codeLanguageLabel(language) || "Code"}>
        <CopyButton label="Copy code" text={content} size="icon-card" />
      </BlockHeader>
      <pre tabIndex={0}>
        <SyntaxCode source={content} language={language} />
      </pre>
    </div>
  );
}

function taskName(
  node: NonNullable<ExtraProps["node"]>["children"][number],
): string {
  if (node.type === "text") return node.value;
  if (node.type !== "element") return "";
  switch (node.tagName) {
    case "input":
    case "ol":
    case "ul":
      return "";
    case "br":
      return " ";
    case "img":
      return String(node.properties.alt ?? "");
    case "p":
      return node.children.map(taskName).join("") + " ";
    default:
      return node.children.map(taskName).join("");
  }
}

function TaskListItem({
  node,
  attributes,
  children,
}: ExtraProps & { attributes: Record<string, unknown>; children: ReactNode }) {
  const source = useContext(MarkdownSource);
  const changeMarker = useContext(ChangeTaskMarker);
  const start = node?.position?.start.offset;
  const end = node?.position?.end.offset;
  // GFM identifies task items before this renders. The item's first brackets
  // hold the marker, including when whitespace in it spans a source line.
  const open = start === undefined ? -1 : source.indexOf("[", start);
  const close = open < 0 ? -1 : source.indexOf("]", open);
  const toggle =
    changeMarker && close > open && end !== undefined && close < end
      ? () =>
          void changeMarker(
            open + 1,
            close,
            !/^[xX]$/.test(source.slice(open + 1, close)),
          )
      : undefined;
  const control = toggle
    ? {
        name: node?.children.map(taskName).join("").trim() || "Checklist item",
        toggle,
      }
    : null;

  return (
    <li
      {...attributes}
      data-task-editable={toggle ? "" : undefined}
      onClick={
        toggle &&
        ((event) => {
          const { target, currentTarget } = event;
          if (
            !(target instanceof Element) ||
            target.closest(
              "li, ul, ol, a, button, input, [role=button], [role=link]",
            ) !== currentTarget ||
            window.getSelection()?.toString()
          )
            return;
          event.stopPropagation();
          toggle();
        })
      }
    >
      <TaskControl.Provider value={control}>
        {Children.map(children, (child) => {
          const name = isValidElement<{ node?: ExtraProps["node"] }>(child)
            ? typeof child.type === "string"
              ? child.type
              : child.props.node?.tagName
            : undefined;
          // A child list has its own checked state. Loose paragraphs can
          // provide a block to decorate without striking the child list.
          return name && ["ul", "ol", "p", "input"].includes(name) ? (
            child
          ) : (
            <span className="markdown-task-text">{child}</span>
          );
        })}
      </TaskControl.Provider>
    </li>
  );
}

// The block holding the mention gets its mark as props, so React owns it and
// every other attribute (a code block's tab stop included) stays untouched.
function mentionBlock(tag: string) {
  return function MentionBlock({
    node,
    children,
    ...props
  }: Record<string, unknown> & ExtraProps) {
    const mark = useContext(MentionTarget);
    const replacement = useContext(AttachmentReplacement);
    const cards = useContext(AttachmentCards);
    const anchors = useContext(HeadingAnchors);
    const folding = useContext(Folding);
    const openFileLine = useContext(FileLineOpener);
    const titledCallouts = useContext(TitledCallouts);
    const ticketCards = useContext(TicketCardOptions);
    const { select } = useContext(TicketNavigation);
    const labelId = useId();
    const offset = (node as PositionedNode | undefined)?.position?.start.offset;
    const outlined =
      anchors && offset !== undefined && /^h[1-4]$/.test(tag)
        ? anchors.get(offset)
        : undefined;
    const attributes = {
      ...props,
      ...(outlined && { id: outlined.id }),
      ...(offset !== undefined &&
        /^h[1-6]$/.test(tag) && {
          "data-heading-offset": offset,
        }),
    };
    const marked =
      mark !== null && isMentionBlock(node as PositionedNode, mark);
    if (outlined?.foldable && folding) {
      const isFolded =
        folding.folded.has(outlined.id) || folding.introFolded.has(outlined.id);
      // A section folded to its first sentence still shows its subsections: it reads as open.
      const showsSubsections =
        folding.introFolded.has(outlined.id) &&
        !folding.folded.has(outlined.id);
      return createElement(
        tag,
        {
          ...attributes,
          "aria-labelledby": labelId,
          "data-foldable": "",
          "data-folded": isFolded ? "" : undefined,
          ...(marked && {
            "data-mention-target": "",
            tabIndex: -1,
            "aria-describedby": mark.describedBy,
          }),
        },
        <button
          type="button"
          className="fold"
          aria-label={`Fold ${outlined.text}`}
          aria-expanded={!isFolded}
          onClick={() => folding.toggle(outlined.id)}
        >
          {isFolded && !showsSubsections ? (
            <DesktopIcon name="ChevronRight" size={14} />
          ) : (
            <DesktopIcon name="ChevronDown" size={14} />
          )}
        </button>,
        <span id={labelId} className="fold-title">
          {children as React.ReactNode}
        </span>,
        isFolded && outlined.summary && (
          <span className="folded-summary">{outlined.summary}</span>
        ),
      );
    }
    const alone =
      cards && (tag === "p" || tag === "li") ? cardLinks(node) : null;
    const standaloneTickets =
      !alone && tag === "p" && (ticketCards.enabled || ticketCards.render)
        ? extractStandaloneTicketLinks(node)
        : null;
    const loneArtifacts =
      !alone && tag === "p" && ticketCards.artifact
        ? extractStandaloneTicketLinks(node, ARTIFACT_LINK_PREFIX)
        : null;
    const blockAttributes = {
      ...attributes,
      ...(marked && {
        "data-mention-target": "",
        tabIndex: -1,
        "aria-describedby": mark.describedBy,
      }),
      ...(alone && { "data-cards": "" }),
    };
    if (standaloneTickets) {
      return (
        <div {...blockAttributes} className="rich-entity-list">
          {standaloneTickets.map((item, index) =>
            ticketCards.render ? (
              <Fragment key={`${item.reference}-${index}`}>
                {ticketCards.render(item.reference, item.label)}
              </Fragment>
            ) : (
              <WorkspaceEntityCard
                key={`${item.reference}-${index}`}
                reference={item.reference}
                {...(item.label !== undefined && { title: item.label })}
                {...(select !== undefined && { onOpen: select })}
              />
            ),
          )}
        </div>
      );
    }
    if (loneArtifacts) {
      return (
        <div {...blockAttributes}>
          {loneArtifacts.map((item, index) => {
            const uri = `${ARTIFACT_LINK_PREFIX}${item.reference}`;
            return (
              <Fragment key={`${uri}-${index}`}>
                {ticketCards.artifact!(
                  uri,
                  <p>
                    <MarkdownLink href={uri}>{item.label ?? uri}</MarkdownLink>
                  </p>,
                )}
              </Fragment>
            );
          })}
        </div>
      );
    }
    if (
      !alone &&
      tag === "li" &&
      String(props.className ?? "")
        .split(" ")
        .includes("task-list-item")
    )
      return (
        <TaskListItem node={node} attributes={blockAttributes}>
          {children as ReactNode}
        </TaskListItem>
      );

    // A card is a block: it cannot sit inside a paragraph, so its row is a div.
    if (!alone && tag === "blockquote") {
      const callout = parseCalloutChildren(
        children as ReactNode,
        titledCallouts,
      );
      if (callout) {
        const { label, icon: CalloutIcon } = CALLOUT_META[callout.kind];
        return (
          <div
            {...blockAttributes}
            className="md-callout"
            data-callout={callout.kind}
            role="note"
            aria-label={callout.title ? `${label}: ${callout.title}` : label}
          >
            <div className="md-callout-head">
              <DesktopIcon name={CalloutIcon} size={14} />
              <span>
                {callout.title && openFileLine
                  ? decorateFileLineNodes(callout.title)
                  : (callout.title ?? label)}
              </span>
            </div>
            <div className="md-callout-body">
              {openFileLine
                ? decorateFileLineNodes(callout.body)
                : callout.body}
            </div>
          </div>
        );
      }
    }
    return createElement(
      alone && tag === "p" ? "div" : tag,
      blockAttributes,
      alone
        ? alone.map((link, index) => (
            <AttachmentCardLink
              key={index}
              uri={link.uri}
              label={link.label}
              onReplace={replacement(link.node as ExtraProps["node"], link.uri)}
            />
          ))
        : openFileLine
          ? decorateFileLineNodes(children as ReactNode)
          : (children as React.ReactNode),
    );
  };
}

const MentionBlockquote = mentionBlock("blockquote");

function tableCell<T extends "td" | "th">(tag: T) {
  return function TableCell({
    node,
    children,
    ...props
  }: ComponentProps<T> & ExtraProps) {
    void node;
    const openFileLine = useContext(FileLineOpener);
    return createElement(
      tag,
      props,
      openFileLine
        ? decorateFileLineNodes(children as ReactNode)
        : (children as ReactNode),
    );
  };
}

function CalloutBlockquote({
  node,
  children,
  ...props
}: ComponentProps<"blockquote"> & ExtraProps) {
  return (
    <MentionBlockquote node={node} {...(props as Record<string, unknown>)}>
      {children}
    </MentionBlockquote>
  );
}

// React treats each component function as a type. Recreating these functions
// during workspace polling would remount diagrams and discard their SVG/state.
const components: Components = {
  a: DocumentLink,
  code: InlineCode,
  img: AttachmentImage,
  input: CheckGlyph,
  td: tableCell("td"),
  th: tableCell("th"),
  table: ({ children, node }) => (
    <div
      data-changed={node?.properties.dataChanged === "" ? "" : undefined}
      className="markdown-table-scroll"
      tabIndex={0}
      role="region"
      aria-label="Table"
    >
      <table>{children}</table>
    </div>
  ),
  pre: CodeBlock,
  ...{ "markdown-block-range": BlockRange },
  ...({ "rich-media-group": RichMediaGroup } as Components),
  ...Object.fromEntries(
    [...MENTION_BLOCKS].map((tag) => [tag, mentionBlock(tag)]),
  ),
  blockquote: CalloutBlockquote,
};

function AttachmentImage({
  src,
  alt,
  node,
}: { src?: string | undefined; alt?: string | undefined } & ExtraProps) {
  const replacement = useContext(AttachmentReplacement);
  const render = useContext(UnattachedImage);
  const original = node?.properties.dataOriginalSource;
  if (render && typeof original === "string")
    return render(original, alt ?? "");
  return src?.startsWith("ticketd://attachment/") ? (
    <InlineAttachmentImage
      uri={src}
      alt={alt ?? ""}
      onReplace={replacement(node, src)}
    />
  ) : (
    <img src={src} alt={alt ?? ""} />
  );
}

function CheckGlyph({
  type,
  checked,
}: { type?: string | undefined; checked?: boolean | undefined } & ExtraProps) {
  const control = useContext(TaskControl);
  if (type !== "checkbox") return null;
  const checkedMark = checked ? "" : undefined;
  if (control)
    return (
      <button
        type="button"
        className="markdown-check"
        data-checked={checkedMark}
        role="checkbox"
        aria-checked={Boolean(checked)}
        aria-label={control.name}
        onClick={(event) => {
          event.stopPropagation();
          control.toggle();
        }}
      >
        <DesktopIcon name="Check" size={12} />
      </button>
    );

  return (
    <span
      className="markdown-check"
      data-checked={checkedMark}
      role="img"
      aria-label={checked ? "Done" : "Not done"}
    >
      <DesktopIcon name="Check" size={12} />
    </span>
  );
}

// Replace only this occurrence. Shared reference definitions and other uses stay unchanged.
function replaceDestination(
  occurrence: string,
  oldUri: string,
  nextUri: string,
): string {
  if (occurrence === `<${oldUri}>`) return `[${oldUri}](${nextUri})`;
  let depth = 0;
  for (
    let index = occurrence.startsWith("!") ? 1 : 0;
    index < occurrence.length;
    index++
  ) {
    if (occurrence[index] === "\\") {
      index += 1;
      continue;
    }
    if (occurrence[index] === "`") {
      const ticks = /^`+/.exec(occurrence.slice(index))?.[0] ?? "`";
      let close = occurrence.indexOf(ticks, index + ticks.length);
      while (
        close >= 0 &&
        (occurrence[close - 1] === "`" ||
          occurrence[close + ticks.length] === "`")
      )
        close = occurrence.indexOf(ticks, close + ticks.length);
      if (close >= 0) {
        index = close + ticks.length - 1;
        continue;
      }
    }
    if (occurrence[index] === "[") depth += 1;
    if (occurrence[index] !== "]" || --depth !== 0) continue;
    const label = occurrence.slice(0, index + 1);
    const tail = occurrence.slice(index + 1);
    const destination = /^\(\s*<?/.exec(tail);
    if (destination && tail.slice(destination[0].length).startsWith(oldUri)) {
      const offset = index + 1 + destination[0].length;
      return (
        occurrence.slice(0, offset) +
        nextUri +
        occurrence.slice(offset + oldUri.length)
      );
    }
    if (!tail || tail.startsWith("[")) return `${label}(${nextUri})`;
    break;
  }
  throw new Error(
    "This reference could not be selected safely. Edit its Markdown source to replace it.",
  );
}

/**
 * Hides what each folded section holds: every block after its heading, up to the
 * next heading of its level or a shallower one. A section folded to its first
 * sentence only hides its own blocks, up to the next heading of any level. The blocks are the rendered
 * Markdown's own elements, so they are marked here instead of wrapped, which
 * keeps the text column where it is. Without folds everything is shown.
 */
function hideFolded(
  root: HTMLElement,
  headings: readonly OutlineHeading[],
  folded: ReadonlySet<string> | undefined,
  introFolded: ReadonlySet<string> | undefined,
) {
  const byId = new Map(headings.map((heading) => [heading.id, heading]));
  let hidingBelow: number | null = null;
  let hidingIntro = false;
  let followsFolded = false;
  for (const element of Array.from(root.children)) {
    const heading = /^H[1-4]$/.test(element.tagName)
      ? byId.get(element.id)
      : undefined;
    if (heading && hidingBelow !== null && heading.level <= hidingBelow)
      hidingBelow = null;
    if (/^H[1-6]$/.test(element.tagName)) hidingIntro = false;
    const hidden = hidingBelow !== null || hidingIntro;
    (element as HTMLElement).hidden = hidden;
    // The heading that follows a folded one sits close under it: folded lines stack.
    element.toggleAttribute("data-after-folded", !hidden && followsFolded);
    if (hidden) continue;
    followsFolded = false;
    if (heading && folded?.has(heading.id)) {
      hidingBelow = heading.level;
      followsFolded = true;
    } else if (heading && introFolded?.has(heading.id)) {
      hidingIntro = true;
      followsFolded = true;
    }
  }
}

function readPlaceMentions(mentions: PlaceMentions) {
  return mentions.current;
}

type StreamingBlock = {
  start: number;
  text: string;
};

const REFERENCE_DEF_RE = /^[ \t]*\[[^\]]+\]:/m;
const MULTILINE_HTML_RE =
  /<!--|<\/?(?:pre|script|style|textarea)\b|<\?|<!\[CDATA\[/i;
const FENCE_OPEN_RE = /^ {0,3}(`{3,}|~{3,})(.*)$/;
const FENCE_CLOSE_RE = /^ {0,3}(`{3,}|~{3,})[ \t]*$/;
const LIST_ITEM_RE = /^ {0,3}(?:[-*+]|\d{1,9}[.)])(?:[ \t]|$)/;
const PROOF_PARAGRAPH_HINT_RE =
  /!\[|ticketd:\/\/attachment\/|\.pdf(?:[?#)\s]|$)/i;
const PROOF_START_RE = /^[ \t]*(?:!|\[|<)/;
const ZERO_CHUNK_STARTS: readonly number[] = [0];

/**
 * Splits a streaming Markdown document at safe top-level blank-line boundaries
 * (outside fenced code blocks, loose lists, blockquotes, tables, and adjacent
 * proof/attachment-card paragraphs) so completed blocks stay memoized while
 * only the active tail block re-parses.
 */
function splitStreamingBlocks(
  source: string,
  keepProofParagraphsTogether: boolean,
): StreamingBlock[] {
  const blocks: StreamingBlock[] = [];
  let fence: { char: string; len: number } | null = null;
  let blockStart = 0;
  let blockNonBlank = false;
  let blankRunStart = -1;
  let blockHasList = false;
  let blockHasBlockquote = false;
  let blockHasTable = false;
  let blockHasProofHint = false;

  let pos = 0;
  const length = source.length;
  while (pos < length) {
    const lineStart = pos;
    let lineEnd = pos;
    while (
      lineEnd < length &&
      source.charCodeAt(lineEnd) !== 10 &&
      source.charCodeAt(lineEnd) !== 13
    ) {
      lineEnd += 1;
    }
    const lineContent = source.slice(lineStart, lineEnd);
    let nextPos = lineEnd;
    if (nextPos < length) {
      if (
        source.charCodeAt(nextPos) === 13 &&
        source.charCodeAt(nextPos + 1) === 10
      ) {
        nextPos += 2;
      } else {
        nextPos += 1;
      }
    }
    pos = nextPos;

    if (fence !== null) {
      const close = FENCE_CLOSE_RE.exec(lineContent);
      const marker = close?.[1];
      if (marker && marker[0] === fence.char && marker.length >= fence.len) {
        fence = null;
      }
      blockNonBlank = true;
      blankRunStart = -1;
      continue;
    }

    const isBlank = /^[ \t]*$/.test(lineContent);
    if (isBlank) {
      if (blockNonBlank && blankRunStart < 0) {
        blankRunStart = lineStart;
      }
      continue;
    }

    if (blankRunStart >= 0 && blockNonBlank) {
      const indentedContinuation = /^(?: {2,}|\t)/.test(lineContent);
      const continuesList =
        blockHasList &&
        (LIST_ITEM_RE.test(lineContent) || /^[ \t]/.test(lineContent));
      const continuesBlockquote =
        blockHasBlockquote && /^ {0,3}>/.test(lineContent);
      const continuesTable = blockHasTable && /^ {0,3}\|/.test(lineContent);
      const continuesProofGroup =
        keepProofParagraphsTogether &&
        blockHasProofHint &&
        (PROOF_START_RE.test(lineContent) ||
          PROOF_PARAGRAPH_HINT_RE.test(lineContent));

      if (
        !indentedContinuation &&
        !continuesList &&
        !continuesBlockquote &&
        !continuesTable &&
        !continuesProofGroup
      ) {
        blocks.push({
          start: blockStart,
          text: source.slice(blockStart, blankRunStart),
        });
        blockStart = lineStart;
        blockHasList = false;
        blockHasBlockquote = false;
        blockHasTable = false;
        blockHasProofHint = false;
      }
    }

    blockNonBlank = true;
    blankRunStart = -1;

    const openFence = FENCE_OPEN_RE.exec(lineContent);
    const fenceMarker = openFence?.[1];
    const fenceInfo = openFence?.[2] ?? "";
    if (fenceMarker && !(fenceMarker[0] === "`" && fenceInfo.includes("`"))) {
      fence = { char: fenceMarker[0]!, len: fenceMarker.length };
      continue;
    }

    if (LIST_ITEM_RE.test(lineContent)) blockHasList = true;
    if (/^ {0,3}>/.test(lineContent)) blockHasBlockquote = true;
    if (/^ {0,3}\|/.test(lineContent)) blockHasTable = true;
    if (
      keepProofParagraphsTogether &&
      PROOF_PARAGRAPH_HINT_RE.test(lineContent)
    ) {
      blockHasProofHint = true;
    }
  }

  if (blockStart < length) {
    const tailEnd =
      fence === null && blankRunStart >= 0 ? blankRunStart : length;
    blocks.push({
      start: blockStart,
      text: source.slice(blockStart, tailEnd),
    });
  }
  return blocks;
}

function shiftChunkStarts(
  starts: readonly number[],
  blockStart: number,
  blockLength: number,
): readonly number[] | undefined {
  const blockEnd = blockStart + blockLength;
  let hasBeforeOrAtStart = false;
  let shifted: number[] | undefined;
  for (let i = 0; i < starts.length; i += 1) {
    const start = starts[i]!;
    if (start <= blockStart) {
      hasBeforeOrAtStart = true;
    } else if (start < blockEnd) {
      if (!shifted) shifted = hasBeforeOrAtStart ? [0] : [];
      shifted.push(start - blockStart);
    } else {
      break;
    }
  }
  if (!shifted) return hasBeforeOrAtStart ? ZERO_CHUNK_STARTS : undefined;
  return shifted;
}

function sameNumberList(
  a: readonly number[] | undefined,
  b: readonly number[] | undefined,
): boolean {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

type MarkdownBlockProps = {
  text: string;
  chunkStarts: readonly number[] | undefined;
  mentions: PlaceMentions;
  groupProofs: boolean;
  attachmentCards: boolean;
  scopedImages: boolean;
};

const MarkdownBlock = memo(
  function MarkdownBlock({
    text,
    chunkStarts,
    mentions,
    groupProofs,
    attachmentCards,
    scopedImages,
  }: MarkdownBlockProps) {
    return (
      <MarkdownSource.Provider value={text}>
        <ReactMarkdown
          remarkPlugins={
            chunkStarts?.length
              ? [...remarkPlugins, [chunkFade, chunkStarts]]
              : remarkPlugins
          }
          rehypePlugins={[
            [attachmentOrder, mentions],
            ...(groupProofs ? [groupProofBlocks] : []),
            ...(attachmentCards ? [cardGaps] : []),
          ]}
          urlTransform={scopedImages ? scopedImageUrl : urlTransform}
          components={components}
        >
          {text}
        </ReactMarkdown>
      </MarkdownSource.Provider>
    );
  },
  (prev, next) =>
    prev.text === next.text &&
    prev.mentions === next.mentions &&
    prev.groupProofs === next.groupProofs &&
    prev.attachmentCards === next.attachmentCards &&
    prev.scopedImages === next.scopedImages &&
    sameNumberList(prev.chunkStarts, next.chunkStarts),
);

const BLOCK_MENTIONS = new WeakMap<PlaceMentions, Map<number, PlaceMentions>>();

function getBlockMentions(root: PlaceMentions, start: number): PlaceMentions {
  let store = BLOCK_MENTIONS.get(root);
  if (!store) {
    store = new Map();
    BLOCK_MENTIONS.set(root, store);
  }
  let existing = store.get(start);
  if (!existing) {
    existing = { current: [] };
    store.set(start, existing);
  }
  return existing;
}

function readBlockMentions(
  root: PlaceMentions,
  starts: readonly number[],
): PlaceMention[] {
  const store = BLOCK_MENTIONS.get(root);
  if (!store) return [];
  const found: PlaceMention[] = [];
  const seen = new Set<string>();
  for (const start of starts) {
    const slot = store.get(start);
    if (!slot) continue;
    for (const item of slot.current) {
      if (!seen.has(item.uri)) {
        seen.add(item.uri);
        found.push(item);
      }
    }
  }
  return found;
}

export const MarkdownDocument = memo(function MarkdownDocument({
  source,
  select,
  revision,
  mention,
  onChange,
  chunkStarts,
  attachmentCards = false,
  entityCards = false,
  titledCallouts = false,
  richMedia = false,
  renderUnattachedImage,
  renderTicketCard,
  renderArtifactCard,
  renderProofGroup,
  onSendToChat,
  onOpenVisualPreview,
  headings,
  folding,
  ranges,
  renderRange,
  onOpenFileLine,
  changed,
}: {
  source: string;
  select?:
    ((reference: string, options?: RecordClickOptions) => void) | undefined;
  revision?: number | undefined;
  /** A passage to mark: highlighted, focusable and described. */
  mention?: MentionMark | undefined;
  onChange?:
    ((source: string, signal: AbortSignal) => void | Promise<void>) | undefined;
  /** Streamed text: source offsets where each newly arrived chunk began; each fades in. */
  chunkStarts?: readonly number[] | undefined;
  /** Show an attachment link that stands alone on its line as a card. */
  attachmentCards?: boolean | undefined;
  /** Show standalone `ticketd://ticket/...` block links as compact entity cards. */
  entityCards?: boolean | undefined;
  /** A plain title on the callout marker line can head a Chat warning or note. */
  titledCallouts?: boolean;
  /** Group 2+ consecutive/paired image or PDF proofs into a 2-up `.rich-media-grid`. */
  richMedia?: boolean | undefined;
  /** Resolve Markdown image paths before any non-attachment image draws. */
  renderUnattachedImage?: RenderImage | undefined;
  /** Custom renderer for standalone `ticketd://ticket/...` entity cards. */
  renderTicketCard?: RenderTicketCard | undefined;
  /** Draws a standalone `ticketd://artifact/` link as a card. */
  renderArtifactCard?:
    ((uri: string, link: ReactNode) => ReactNode) | undefined;
  /** Custom renderer for 2-up proof groups in transcripts. */
  renderProofGroup?:
    ((proofs: readonly MarkdownProofItem[]) => ReactNode) | undefined;
  /** Host-confirmed Send to Chat callback for `visual` / `ticketd-visual` cards. */
  onSendToChat?: ((prompt: string, title?: string) => void) | undefined;
  /** Optional callback to open an HTML/SVG visual card in preview. */
  onOpenVisualPreview?: ((source: string, title: string) => void) | undefined;
  /** The Document's outline: each of these headings is rendered with its anchor as its `id`. */
  headings?: readonly OutlineHeading[] | undefined;
  /** Folds hide the sections named here and give each foldable heading its chevron. */
  folding?: SectionFolding | undefined;
  /** Mark the blocks holding these source offsets as changed since last read. */
  changed?: readonly number[] | undefined;
  /** Group top-level blocks at these source offsets. */
  ranges?: readonly MarkdownBlockRange[] | undefined;
  renderRange?: RenderBlockRange | undefined;
  onOpenFileLine?: FileLineOpenHandler | undefined;
}) {
  const currentSource = useRef(source);
  const recovery = useDraftRecovery();
  const statusLine = useStatusLine();
  const replacementHistory = useRef<string | null>(null);
  useEffect(
    () => () => {
      const owner = replacementHistory.current;
      if (owner) void recovery.put(owner, null, []).catch(() => {});
    },
    [recovery],
  );
  useLayoutEffect(() => {
    currentSource.current = source;
  }, [source]);
  const changeTaskMarker = useCallback(
    async (start: number, end: number, checked: boolean) => {
      if (!onChange || currentSource.current !== source) return;
      const next =
        source.slice(0, start) + (checked ? "x" : " ") + source.slice(end);
      try {
        await onChange(next, new AbortController().signal);
      } catch {
        statusLine.show({
          tone: "error",
          message: "Couldn't change checklist item",
        });
      }
    },
    [onChange, source, statusLine],
  );
  const replacement = useCallback(
    (node: ExtraProps["node"], uri: string) => {
      const start = node?.position?.start.offset;
      const end = node?.position?.end.offset;
      if (!onChange || start === undefined || end === undefined)
        return undefined;
      const snapshot = source;
      return async (
        file: Attachment,
        _requestId: string,
        signal: AbortSignal,
      ) => {
        const nextUri = await attachments.uri(file.id);
        signal.throwIfAborted();
        replacementHistory.current ??= `undo:attachment-replacement:${crypto.randomUUID()}`;
        await recovery.put(
          replacementHistory.current,
          null,
          [snapshot, `[File](${nextUri})`],
          "undo",
        );
        signal.throwIfAborted();
        if (currentSource.current !== snapshot)
          throw new Error(
            "The content changed while choosing a replacement. Close the preview and select the reference again.",
          );
        await onChange(
          snapshot.slice(0, start) +
            replaceDestination(snapshot.slice(start, end), uri, nextUri) +
            snapshot.slice(end),
          signal,
        );
      };
    },
    [onChange, recovery, source],
  );
  const replacementValue = onChange ? replacement : NOOP_REPLACEMENT;
  // The files this text links or shows, in reading order, noted while it parses.
  const [mentions] = useState<PlaceMentions>(() => ({ current: [] }));
  const streamingBlockStarts = useRef<readonly number[] | null>(null);
  const place = useCallback(() => {
    const starts = streamingBlockStarts.current;
    const list = starts
      ? readBlockMentions(mentions, starts)
      : readPlaceMentions(mentions);
    return list.map(({ uri, node }) => ({
      uri,
      replace: replacementValue(node, uri),
    }));
  }, [mentions, replacementValue]);
  // Parsing is the cost (about 70 ms at 50 kB): cache the text and fade marks.
  // What a block needs besides its text reaches it through the providers below.
  const scopedImages = renderUnattachedImage !== undefined;
  const groupProofs = richMedia || renderProofGroup !== undefined;
  const canSplitStreaming = Boolean(
    chunkStarts?.length &&
    !headings &&
    !ranges &&
    !changed &&
    !onChange &&
    !mention &&
    !source.includes("[^") &&
    !REFERENCE_DEF_RE.test(source) &&
    !MULTILINE_HTML_RE.test(source),
  );
  const streamingBlocks = useMemo(
    () =>
      canSplitStreaming
        ? splitStreamingBlocks(source, groupProofs || attachmentCards)
        : null,
    [canSplitStreaming, source, groupProofs, attachmentCards],
  );
  useLayoutEffect(() => {
    streamingBlockStarts.current = streamingBlocks
      ? streamingBlocks.map((block) => block.start)
      : null;
  }, [streamingBlocks]);
  const rendered = useMemo(() => {
    if (streamingBlocks && chunkStarts?.length) {
      return streamingBlocks.map((block) => (
        <MarkdownBlock
          key={block.start}
          text={block.text}
          chunkStarts={shiftChunkStarts(
            chunkStarts,
            block.start,
            block.text.length,
          )}
          mentions={getBlockMentions(mentions, block.start)}
          groupProofs={groupProofs}
          attachmentCards={attachmentCards}
          scopedImages={scopedImages}
        />
      ));
    }
    return (
      <ReactMarkdown
        remarkPlugins={
          chunkStarts?.length
            ? [...remarkPlugins, [chunkFade, chunkStarts]]
            : remarkPlugins
        }
        rehypePlugins={[
          [attachmentOrder, mentions],
          ...(groupProofs ? [groupProofBlocks] : []),
          ...(attachmentCards ? [cardGaps] : []),
          ...(changed ? [[changedMarks, changed] satisfies Pluggable] : []),
          ...(ranges ? [[blockRanges, ranges] satisfies Pluggable] : []),
        ]}
        urlTransform={scopedImages ? scopedImageUrl : urlTransform}
        components={components}
      >
        {source}
      </ReactMarkdown>
    );
  }, [
    streamingBlocks,
    source,
    chunkStarts,
    mentions,
    groupProofs,
    attachmentCards,
    ranges,
    changed,
    scopedImages,
  ]);
  const anchors = useMemo(
    () => headings && new Map(headings.map((h) => [h.offset, h])),
    [headings],
  );
  const root = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (root.current && headings)
      hideFolded(root.current, headings, folding?.folded, folding?.introFolded);
  }, [rendered, headings, folding?.folded, folding?.introFolded]);
  const ticketNavigation = useMemo(
    () => ({ select, revision }),
    [select, revision],
  );
  const taskMarker = useMemo(
    () => (onChange ? changeTaskMarker : null),
    [onChange, changeTaskMarker],
  );
  const ticketCardOptions = useMemo(
    () => ({
      enabled: entityCards,
      render: renderTicketCard,
      artifact: renderArtifactCard,
    }),
    [entityCards, renderTicketCard, renderArtifactCard],
  );
  const visualActions = useMemo(
    () => ({ onSendToChat, onOpenVisualPreview }),
    [onSendToChat, onOpenVisualPreview],
  );
  return (
    <div className="markdown-document" ref={root}>
      <TicketNavigation.Provider value={ticketNavigation}>
        <MentionTarget.Provider value={mention ?? null}>
          <HeadingAnchors.Provider value={anchors ?? null}>
            <Folding.Provider value={folding ?? null}>
              <MarkdownSource.Provider value={source}>
                <AttachmentReplacement.Provider value={replacementValue}>
                  <AttachmentCards.Provider value={attachmentCards}>
                    <AttachmentPlace.Provider value={place}>
                      <BlockRangeRenderer.Provider value={renderRange ?? null}>
                        <ChangeTaskMarker.Provider value={taskMarker}>
                          <FileLineOpener.Provider
                            value={onOpenFileLine ?? null}
                          >
                            <TicketCardOptions.Provider
                              value={ticketCardOptions}
                            >
                              <VisualActions.Provider value={visualActions}>
                                <RichMediaRenderer.Provider
                                  value={renderProofGroup}
                                >
                                  <UnattachedImage
                                    value={renderUnattachedImage}
                                  >
                                    <TitledCallouts value={titledCallouts}>
                                      {rendered}
                                    </TitledCallouts>
                                  </UnattachedImage>
                                </RichMediaRenderer.Provider>
                              </VisualActions.Provider>
                            </TicketCardOptions.Provider>
                          </FileLineOpener.Provider>
                        </ChangeTaskMarker.Provider>
                      </BlockRangeRenderer.Provider>
                    </AttachmentPlace.Provider>
                  </AttachmentCards.Provider>
                </AttachmentReplacement.Provider>
              </MarkdownSource.Provider>
            </Folding.Provider>
          </HeadingAnchors.Provider>
        </MentionTarget.Provider>
      </TicketNavigation.Provider>
    </div>
  );
});
