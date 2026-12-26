/** The panel's frame and the quote a discussion is on, shared by each of its views. */
import { Button } from "@/components/ui/button";
import type { ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";

export type PanelChrome = {
  back: ReactNode;
  /** Goes to the list from a menu, where the header draws no way back. */
  all?: (() => void) | undefined;
  onClose: () => void;
  /** What went wrong with the source's list or the last write. */
  failure: ReactNode;
};

export function PanelShell({
  chrome,
  actions,
  footer,
  children,
}: {
  chrome: PanelChrome;
  actions?: ReactNode;
  footer?: ReactNode;
  children: ReactNode;
}) {
  return (
    <>
      <header className="discussion-bar">
        {/* Shown only where the panel lies over its source. */}
        <span className="discussion-source-back">
          <Button
            type="button"
            variant="ghost-foreground"
            size="control"
            onClick={chrome.onClose}
          >
            <DesktopIcon name="ArrowLeft" />
            Source
          </Button>
        </span>
        {chrome.back}
        <h2>Discussion</h2>
        <div className="discussion-bar-actions">
          {actions}
          <IconButton
            label="Close discussion"
            size="icon-control"
            onClick={chrome.onClose}
          >
            <DesktopIcon name="X" />
          </IconButton>
        </div>
      </header>
      <div className="discussion-scroll q-scroll">
        <div className="discussion-body">
          {chrome.failure}
          {children}
        </div>
      </div>
      {footer && <div className="discussion-foot">{footer}</div>}
    </>
  );
}

export type Quote = {
  /** Where the words are, such as a section's heading. */
  label: string;
  /** The words themselves; nothing for a whole source. */
  text?: string | undefined;
  /** `text` names what is discussed, so it is not set in quotation marks. */
  plain?: boolean | undefined;
  /** The words are no longer where they were. */
  lost?: boolean | undefined;
  /** Scrolls the source to them. */
  onShow?: (() => void) | undefined;
  /** What `onShow` does, where the source is not text. */
  showLabel?: string | undefined;
};

export function QuoteHeader({
  quote,
  aside,
  jump,
}: {
  quote: Quote;
  /** Beside the quote: what goes with the next message. */
  aside?: ReactNode;
  /** Drawn where the quote's arrow stands, for a quote that leads elsewhere. */
  jump?: { label: string; run: () => void } | null | undefined;
}) {
  const words = (
    <span className="discussion-quote-words">
      <span className="discussion-muted">{quote.label}</span>
      {quote.text && (
        <span className="discussion-quoted">
          {quote.plain ? quote.text : `“${quote.text}”`}
        </span>
      )}
    </span>
  );
  const arrow = <DesktopIcon name="ArrowLeft" size={15} />;
  return (
    <div className="discussion-quote-row">
      <div className="discussion-quote-box" data-lost={quote.lost || undefined}>
        {quote.onShow ? (
          <button
            type="button"
            className="discussion-quote"
            aria-label={quote.showLabel ?? "Show passage"}
            onClick={quote.onShow}
          >
            {words}
            {!jump && <span className="discussion-jump">{arrow}</span>}
          </button>
        ) : (
          <div className="discussion-quote">{words}</div>
        )}
        {jump && (
          <IconButton label={jump.label} size="icon-control" onClick={jump.run}>
            {arrow}
          </IconButton>
        )}
      </div>
      {aside}
    </div>
  );
}

/** A state a discussion is in, with what can be done about it. */
export function Issue({
  icon = "TriangleAlert",
  title,
  text,
  children,
}: {
  icon?: "TriangleAlert" | "Monitor" | "Info";
  title: string;
  text: string;
  children?: ReactNode;
}) {
  return (
    <section className="discussion-issue" aria-label={title}>
      <h3>
        <DesktopIcon name={icon} />
        {title}
      </h3>
      <p>{text}</p>
      {children && <div className="discussion-issue-actions">{children}</div>}
    </section>
  );
}
