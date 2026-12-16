import {
  useId,
  type CSSProperties,
  type MouseEventHandler,
  type ReactNode,
  type Ref,
} from "react";
import { Tooltip } from "@/components/ui/tooltip";
import "./file-card.css";

const defaultWidth = 176;

export function ReportCardStill({ srcdoc }: { srcdoc: string }) {
  return (
    <iframe
      className="file-card-still"
      aria-hidden="true"
      tabIndex={-1}
      inert
      sandbox=""
      referrerPolicy="no-referrer"
      srcDoc={srcdoc}
    />
  );
}

export function FileCardExcerpt({ text }: { text: string }) {
  const excerpt = text.trim();
  if (!excerpt) return null;
  return (
    <span className="file-card-still file-card-excerpt">
      {excerpt.length > 400 ? `${excerpt.slice(0, 400).trimEnd()}…` : excerpt}
    </span>
  );
}

/**
 * One file or Document as a mat-framed card (10px sheet -> 4px mat -> 6px
 * preview frame), with one button that opens it. A 16:10 frame holds a labeled
 * tile (the family glyph over the extension) with the `still`, once there is
 * one, fading in over it, so nothing moves when it arrives. The name wraps
 * cleanly up to two lines via `overflow-wrap: anywhere` instead of awkward
 * middle truncation; `tooltip` shows the full name when different or clipped.
 */
export function FileCard({
  name,
  tooltip,
  caption,
  meta,
  glyph,
  label,
  still,
  onOpen,
  action,
  ref,
  width = defaultWidth,
}: {
  name: string;
  tooltip?: string | undefined;
  caption: ReactNode;
  /** Optional internal footer metadata line (for example, Document origin). */
  meta?: ReactNode;
  glyph: ReactNode;
  /** The tile's word: the extension, or "DOC". */
  label: string;
  still?: ReactNode;
  onOpen: MouseEventHandler<HTMLButtonElement>;
  /** A reserved corner action, revealed on hover and focus. */
  action?: ReactNode;
  ref?: Ref<HTMLDivElement>;
  width?: number | undefined;
}) {
  const captionId = useId();
  const nameLine = <span className="file-card-name">{name}</span>;
  const tooltipContent = tooltip ?? name;
  return (
    <div
      ref={ref}
      className="file-card"
      data-action={action ? "" : undefined}
      style={{ "--file-card-width": width } as CSSProperties}
    >
      <button
        type="button"
        className="file-card-open"
        aria-label={name}
        aria-describedby={captionId}
        onClick={onOpen}
      >
        <span className="file-card-frame">
          <span className="file-card-tile" aria-hidden="true">
            {glyph}
            <span className="file-card-label sr-only">{label}</span>
          </span>
          {still}
          <span className="file-card-badge" aria-hidden="true">
            {label}
          </span>
        </span>
        <span className="file-card-band">
          <Tooltip content={tooltipContent} overflowOnly={!tooltip}>
            {nameLine}
          </Tooltip>
          <small id={captionId} className="file-card-caption">
            <span>{caption}</span>
            {meta && (
              <>
                <span aria-hidden="true"> · </span>
                <span>{meta}</span>
              </>
            )}
          </small>
        </span>
      </button>
      {action && <span className="file-card-action">{action}</span>}
    </div>
  );
}
