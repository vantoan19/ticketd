import { memo, useContext, type SyntheticEvent } from "react";
import ReactMarkdown, {
  defaultUrlTransform,
  type Components,
} from "react-markdown";
import remarkGfm from "remark-gfm";
import { Button } from "@/components/ui/button";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import { AttachmentLink } from "@/features/attachments/AttachmentLink";
import { boldOnly } from "@/features/markdown/bold-only";
import { htmlAsText } from "@/features/markdown/html-as-text";
import { useInlineImage } from "@/features/markdown/use-inline-image";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { HarnessMark } from "@/features/chats/HarnessMark";
import type { Note } from "./api";
import { TagChips } from "./NoteTags";
import type { NoteLink } from "./note-links";
import { pieces } from "./pieces";
import { NoteRefs } from "./NoteRefs";

type MdNode = {
  type: string;
  value?: string;
  data?: object;
  children?: MdNode[] | undefined;
};

/** A note's pictures lie on top of its card, wherever they were written. */
function picturesOnTop() {
  return (tree: MdNode) => {
    const pictures: MdNode[] = [];
    const lift = (node: MdNode): boolean => {
      if (node.type === "image") {
        pictures.push(node);
        return false;
      }
      if (!node.children?.length) return true;
      node.children = node.children.filter(lift);
      // What held only a picture goes with it; a table keeps its empty cells.
      return node.type === "tableCell" || node.children.length > 0;
    };
    lift(tree);
    tree.children = [...pictures, ...(tree.children ?? [])];
  };
}

/** Each written line is its own block, as Quick Capture's field shows it. */
function writtenLines() {
  const split = (node: MdNode): MdNode[] => {
    if (node.type === "blockquote")
      node.children = node.children?.flatMap(split);
    if (node.type !== "paragraph") return [node];
    let line: MdNode[] = [];
    const lines = [line];
    for (const child of node.children ?? []) {
      const parts =
        child.type === "text" ? (child.value ?? "").split("\n") : null;
      if (child.type === "break") lines.push((line = []));
      else if (!parts) line.push(child);
      else
        parts.forEach((value, index) => {
          if (index) lines.push((line = []));
          if (value) line.push({ type: "text", value });
        });
    }
    return lines.map((children) => ({ type: "paragraph", children }));
  };
  return (tree: MdNode) => {
    tree.children = tree.children?.flatMap(split);
  };
}

/** Marks the words that were looked for. */
function markedWords(words: string) {
  const needle = words.toLowerCase();
  const split = (node: MdNode): MdNode[] => {
    if (node.type !== "text" || !node.value) {
      if (node.children) node.children = node.children.flatMap(split);
      return [node];
    }
    return pieces(node.value, needle).map(([value, found]) =>
      found
        ? {
            type: "emphasis",
            data: { hName: "mark", hProperties: { className: "wb-mk" } },
            children: [{ type: "text", value }],
          }
        : { type: "text", value },
    );
  };
  return () => (tree: MdNode) => void split(tree);
}

const remarkPlugins = [
  remarkGfm,
  htmlAsText,
  picturesOnTop,
  writtenLines,
  boldOnly,
];
const urlTransform = (url: string) =>
  url.startsWith("ticketd:") ? url : defaultUrlTransform(url);

function NotePicture({
  uri,
  alt,
  opens = false,
}: {
  uri: string;
  alt: string;
  opens?: boolean;
}) {
  const open = useContext(AttachmentOpenInPane);
  const { url } = useInlineImage(uri);
  const image = url ? (
    <img className="wb-shot" src={url} alt={alt} />
  ) : (
    // The picture's place while it loads or when this device does not hold it.
    <span className="wb-shot">{alt}</span>
  );
  if (!opens || !open || !uri.startsWith("ticketd://attachment/")) return image;
  return (
    <span className="nodrag nopan block">
      <Button
        type="button"
        variant="card"
        size="card"
        className="w-full"
        aria-label={alt ? "Open " + alt : "Open picture"}
        onDoubleClick={stop}
        onClick={(event) => {
          stop(event);
          open(uri, alt, event.currentTarget);
        }}
      >
        {image}
      </Button>
    </span>
  );
}

const components = {
  img: ({ src, alt }) => (
    <NotePicture uri={String(src ?? "")} alt={alt ?? ""} />
  ),
  // Drawn as a link but not one: a click on the card belongs to the note.
  a: ({ href, children }) => (
    <u>
      {String(children) === href ? href.replace(/^https?:\/\//, "") : children}
    </u>
  ),
} satisfies Components;

const stop = (event: SyntheticEvent) => event.stopPropagation();

/** On an open board a file's link does open it: a recording is only a link. */
const openComponents: Components = {
  ...components,
  img: ({ src, alt }) => (
    <NotePicture uri={String(src ?? "")} alt={alt ?? ""} opens />
  ),
  a: ({ href, children }) =>
    href?.startsWith("ticketd://attachment/") ? (
      // The card's own click selects the note.
      <span className="nodrag nopan" onClick={stop} onDoubleClick={stop}>
        <AttachmentLink uri={href}>{children}</AttachmentLink>
      </span>
    ) : (
      components.a({ href, children })
    ),
};

/**
 * A note's Markdown, parsed again only when its words or the marked ones
 * change: dragging, selecting and typing elsewhere redraw every card.
 */
const NoteText = memo(function NoteText({
  body,
  mark,
  opens = false,
}: {
  body: string;
  mark?: string | undefined;
  /** Files open from their links. */
  opens?: boolean;
}) {
  return (
    <ReactMarkdown
      remarkPlugins={
        mark ? [...remarkPlugins, markedWords(mark)] : remarkPlugins
      }
      components={opens ? openComponents : components}
      urlTransform={urlTransform}
    >
      {body}
    </ReactMarkdown>
  );
});

/** The pictures at the top of a note that is being written. */
export function NotePictures({ markdown }: { markdown: string }) {
  if (!markdown) return null;
  return <NoteText body={markdown} />;
}

const AUTHORS: Record<string, string> = {
  codex: "Codex",
  "claude-code": "Claude Code",
};

/** A note on the desk or a board; `writer` takes its place while it is written. */
export function NoteCard({
  note,
  selected,
  writer,
  dimmed,
  links,
  onOpenLink,
  going = false,
  onOrigin,
  mark,
}: {
  /** Words to mark in the note: where a search or Find led. */
  mark?: string | undefined;
  note: Note;
  selected: boolean;
  writer?: React.ReactNode;
  /** Faded: a tag filter does not match it. */
  dimmed?: boolean | undefined;
  links?: readonly NoteLink[] | undefined;
  onOpenLink?: ((link: NoteLink) => void) | undefined;
  /** Goes with the next message of the Chat beside the board. */
  going?: boolean;
  /** Opens the Chat the note came from, when it is on this computer. */
  onOrigin?: ((chatId: string) => void) | undefined;
}) {
  return (
    <article
      className="wb-note"
      data-color={note.color ?? undefined}
      data-selected={selected || undefined}
      data-editing={writer ? "" : undefined}
      data-dimmed={dimmed || undefined}
      aria-current={selected || undefined}
      style={{ left: note.x, top: note.y, width: note.width }}
    >
      <div className="wb-md">
        {writer ?? (
          <NoteText body={note.body} mark={mark} opens={Boolean(onOpenLink)} />
        )}
      </div>
      {Boolean(note.tags?.length || links?.length || note.author) && (
        <footer className="wb-note-foot">
          <TagChips tags={note.tags} />
          {links && <NoteRefs links={links} onOpen={onOpenLink} />}
          {note.author &&
            (note.chat_id && onOrigin ? (
              <button
                type="button"
                className="wb-by nodrag nopan"
                onClick={() => onOrigin(note.chat_id!)}
              >
                <HarnessMark
                  harness={note.author}
                  name={AUTHORS[note.author] ?? note.author}
                  decorative
                />
                {AUTHORS[note.author] ?? note.author}
              </button>
            ) : (
              <span className="wb-by">
                <HarnessMark
                  harness={note.author}
                  name={AUTHORS[note.author] ?? note.author}
                  decorative
                />
                {AUTHORS[note.author] ?? note.author}
              </span>
            ))}
        </footer>
      )}
      {going && (
        <i
          className="wb-going"
          role="img"
          aria-label="Goes with your next message"
        >
          <DesktopIcon name="MessageSquare" size={12} />
        </i>
      )}
    </article>
  );
}
