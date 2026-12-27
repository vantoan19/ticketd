/** A source's discussions as rows: at the foot of a Document, and in the panel. */
import { Tooltip } from "@/components/ui/tooltip";
import type { ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { Discussion } from "@/lib/api/discussions";
import type { RowWords } from "./row-words";

function count(item: Discussion) {
  if (item.resolved_at) return "Resolved";
  return `${item.entry_count} ${item.entry_count === 1 ? "message" : "messages"}`;
}

function Row({
  icon,
  title,
  meta,
  onOpen,
}: {
  icon: "MessageSquare" | "FileText";
  title: string;
  meta: string;
  onOpen: () => void;
}) {
  return (
    <li>
      <button type="button" className="discussion-row" onClick={onOpen}>
        <DesktopIcon name={icon} />
        <span className="discussion-row-words">
          <Tooltip content={title} overflowOnly>
            <strong>{title}</strong>
          </Tooltip>
          <small>{meta}</small>
        </span>
        <DesktopIcon name="ChevronRight" size={14} />
      </button>
    </li>
  );
}

export function DiscussionRows({
  items,
  words,
  onOpen,
  children,
}: {
  items: Discussion[];
  words: RowWords;
  onOpen: (id: string) => void;
  children?: ReactNode;
}) {
  return (
    <ul className="discussion-rows">
      {items.map((item) => (
        <Row
          key={item.id}
          icon="MessageSquare"
          title={words(item)}
          meta={count(item)}
          onOpen={() => onOpen(item.id)}
        />
      ))}
      {children}
    </ul>
  );
}

/** The "Discussions" list a source shows under its own content. */
export function DiscussionIndex({
  items,
  words,
  whole,
  onOpen,
  onWhole,
  footer,
}: {
  items: Discussion[];
  words: RowWords;
  /** What the source as a whole is called, such as "Document". */
  whole: string;
  onOpen: (item: Discussion) => void;
  onWhole: () => void;
  footer?: ReactNode;
}) {
  const onWholeSource = items.filter((item) => !item.anchor);
  return (
    <section className="discussion-index" aria-label="Discussions">
      <h2>Discussions</h2>
      <DiscussionRows
        items={items.filter((item) => item.anchor)}
        words={words}
        onOpen={(id) => onOpen(items.find((item) => item.id === id)!)}
      >
        {onWholeSource.map((item) => (
          <Row
            key={item.id}
            icon="FileText"
            title={`Whole ${whole}`}
            meta={count(item)}
            onOpen={() => onOpen(item)}
          />
        ))}
        {onWholeSource.length === 0 && (
          <Row
            icon="FileText"
            title={`Whole ${whole}`}
            meta="Start a discussion"
            onOpen={onWhole}
          />
        )}
      </DiscussionRows>
      {footer}
    </section>
  );
}
