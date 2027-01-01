/**
 * The docked "Discussion" panel, for any source. A surface tells it what there is to
 * discuss, what a new comment would be on and how to show one discussion; nothing here
 * knows what a Document, Ticket, Plan or File is.
 */
import { useEffect, type ReactNode, useRef } from "react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { discussions, type Discussion } from "@/lib/api/discussions";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { useVisible } from "@/lib/workspace-reads/visibility-context";
import { DiscussionRows } from "./DiscussionIndex";
import type { RowWords } from "./row-words";
import { PanelShell, type PanelChrome } from "./PanelShell";
import "@/features/agents/agents.css";
import "./discussions.css";

/** A discussion's id, the box for a new one, or the list. Null picks what is there. */
export type PanelView = "new" | "list" | (string & {}) | null;

export type DiscussionGroup = {
  label: string;
  /** Shown beside the group's heading, such as a way to its source. */
  action?: ReactNode;
  items: Discussion[];
};

export function DiscussionPanel({
  className,
  groups,
  words,
  view,
  onView,
  indexed = false,
  failure,
  onRetry,
  resolved,
  onResolved,
  more,
  onClose,
  fresh,
  thread,
  ownList,
  below,
  active = true,
  takesFocus = false,
}: {
  /** Opened away from the button that asked for it, so focus follows. */
  takesFocus?: boolean;
  /** False while the source is kept mounted out of view, where nothing is read. */
  active?: boolean;
  className?: string;
  groups: DiscussionGroup[];
  words: RowWords;
  view: PanelView;
  onView: (view: PanelView) => void;
  /** Whether the source lists its discussions itself, so the panel needs no way back. */
  indexed?: boolean;
  failure: FailureDescription | null;
  onRetry: () => void;
  resolved: boolean;
  onResolved: (resolved: boolean) => void;
  /** Loads the next page, when there is one. */
  more?: (() => void) | undefined;
  onClose: () => void;
  /** The box for a new comment; null where the source takes none. */
  fresh: ((chrome: PanelChrome) => ReactNode) | null;
  thread: (item: Discussion, chrome: PanelChrome) => ReactNode;
  /** A surface that lists its discussions its own way, with what stands below. */
  ownList?: { body: ReactNode; footer: ReactNode } | undefined;
  /** What stands below every view of the panel. */
  below?: ReactNode;
}) {
  const items = groups.flatMap((group) => group.items);
  const chosen = items.find((item) => item.id === view);
  const shown =
    chosen ?? (view === null && items.length === 1 ? items[0] : undefined);
  const list =
    !shown && view !== "new" && (view === "list" || items.length > 0);

  // An answer on screen here is read in the discussion's Chat too.
  const visible = useVisible();
  const read = visible && active && shown ? shown : null;
  useEffect(() => {
    // A failure leaves the Chat unread, where it can still be read.
    if (read) discussions.seen([read.id]).catch(() => {});
  }, [read]);

  const frame = useRef<HTMLElement>(null);
  useEffect(() => {
    if (!takesFocus || frame.current?.contains(document.activeElement)) return;
    frame.current?.focus({ preventScroll: true });
  }, [takesFocus]);
  // The row or box that held focus is gone when another view opens. Focus that the
  // person has moved elsewhere since stays there.
  const keepsFocus = takesFocus || ownList !== undefined;
  const lastView = useRef(view);
  useEffect(() => {
    if (lastView.current === view) return;
    lastView.current = view;
    if (keepsFocus && document.activeElement === document.body)
      frame.current?.focus({ preventScroll: true });
  }, [keepsFocus, view]);

  const chrome: PanelChrome = {
    onClose,
    back: !indexed && (
      <IconButton
        label="All discussions"
        size="icon-control"
        onClick={() => onView("list")}
      >
        <DesktopIcon name="ArrowLeft" />
      </IconButton>
    ),
    failure: failure && (
      <FailureAlert size="compact" failure={failure} onRetry={onRetry} />
    ),
  };

  return (
    <aside
      ref={frame}
      tabIndex={-1}
      className={
        className ? `document-discussions ${className}` : "document-discussions"
      }
      aria-label="Discussion"
      onKeyDown={(event) => {
        if (event.key !== "Escape" || event.defaultPrevented) return;
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }}
    >
      {shown ? (
        // Each discussion keeps its own state.
        <div className="discussion-view" key={shown.id}>
          {thread(
            shown,
            // The only discussion needs no arrow to a list of one.
            items.length > 1 || indexed
              ? chrome
              : { ...chrome, back: false, all: () => onView("list") },
          )}
        </div>
      ) : list && ownList ? (
        <PanelShell chrome={{ ...chrome, back: false }} footer={ownList.footer}>
          {ownList.body}
        </PanelShell>
      ) : list || !fresh ? (
        <PanelShell
          chrome={{ ...chrome, back: false }}
          actions={
            fresh && (
              <IconButton
                label="New comment"
                size="icon-control"
                onClick={() => onView("new")}
              >
                <DesktopIcon name="Plus" />
              </IconButton>
            )
          }
        >
          {items.length === 0 && (
            <p className="discussion-muted">No discussions yet.</p>
          )}
          {groups.map(
            (group) =>
              group.items.length > 0 && (
                <section key={group.label} aria-label={group.label}>
                  {groups.length > 1 && (
                    <header className="discussion-group">
                      <h3>{group.label}</h3>
                      {group.action}
                    </header>
                  )}
                  <DiscussionRows
                    items={group.items}
                    words={words}
                    onOpen={onView}
                  />
                </section>
              ),
          )}
          {more && (
            <Button type="button" variant="ghost" size="control" onClick={more}>
              Show more
            </Button>
          )}
          <Button
            type="button"
            variant="ghost"
            size="control"
            aria-pressed={resolved}
            onClick={() => onResolved(!resolved)}
          >
            Show resolved
          </Button>
        </PanelShell>
      ) : (
        <div className="discussion-view">
          {fresh(items.length ? chrome : { ...chrome, back: false })}
        </div>
      )}
      {below}
    </aside>
  );
}
