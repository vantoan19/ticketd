import type { ReactNode, Ref } from "react";
import { cn } from "cn";
import { Count } from "@/components/ui/count";
import "./density.css";
import "./section-header.css";

/**
 * The heading row every section shares: a title in the heading role (`level`
 * picks h1 to h4, default h3), an optional `count`, optional controls after
 * it (`children`: a segmented control, progress, a caption), and `actions`
 * pushed to the end. `caption` is a muted line of its own under the row. Space,
 * not a hairline, sets sections apart (DESIGN.md section 8).
 * It owns no data.
 */
export function SectionHeader({
  title,
  titleId,
  level = 3,
  count,
  children,
  actions,
  caption,
  variant,
  bar = false,
  focusTarget = false,
  headingRef,
  className,
}: {
  title: ReactNode;
  titleId?: string;
  level?: 1 | 2 | 3 | 4;
  count?: ReactNode;
  children?: ReactNode;
  actions?: ReactNode;
  /** A muted note on its own line under the row, at every width. */
  caption?: ReactNode;
  /** `compact`: a reading-column heading with close count spacing and quiet
   *  actions. `settings`: the row name's role over a ui-size caption. */
  variant?: "compact" | "settings" | undefined;
  /** A fixed 44px band that opens a panel, with a hairline under it. */
  bar?: boolean;
  /** The heading takes focus when the control that held it goes away (a step's heading). */
  focusTarget?: boolean;
  /** Gives the caller a programmatically focusable heading. */
  headingRef?: Ref<HTMLHeadingElement> | undefined;
  className?: string;
}) {
  const Heading = `h${level}` as const;
  return (
    <div
      data-slot="section-header"
      data-variant={variant}
      data-bar={bar ? "" : undefined}
      className={cn("ui-section-header", className)}
    >
      {/* The count is part of the heading, so the name stays “Evidence 2”. */}
      <Heading
        id={titleId}
        ref={headingRef}
        tabIndex={focusTarget || headingRef ? -1 : undefined}
        data-focus-target={focusTarget ? "" : undefined}
      >
        {title}
        {count != null && (
          <>
            {" "}
            <Count>{count}</Count>
          </>
        )}
      </Heading>
      {children}
      {actions && <span data-slot="section-header-actions">{actions}</span>}
      {caption && <small data-slot="section-header-caption">{caption}</small>}
    </div>
  );
}
