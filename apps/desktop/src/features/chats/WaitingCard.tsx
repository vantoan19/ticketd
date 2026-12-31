import { cn } from "cn";
import type { ReactNode, Ref } from "react";
import { Clamp } from "@/components/ui/disclosure";
import { StatusDot } from "@/components/ui/status-dot";

/**
 * Shared first line for every card above the message box and above a
 * sub-agent's foot: amber attention dot, title, optional right-aligned time
 * and trailing controls (such as a request pager).
 */
export function WaitingCardHead({
  title,
  titleId,
  titleRef,
  titleTabIndex,
  titleDescribedBy,
  maxTitleLines,
  meta,
  time,
  aside,
  as = "h3",
  dataSlot,
  className,
}: {
  title: ReactNode;
  titleId?: string | undefined;
  titleRef?: Ref<HTMLHeadingElement>;
  titleTabIndex?: number | undefined;
  titleDescribedBy?: string | undefined;
  maxTitleLines?: number | undefined;
  meta?: ReactNode;
  time?: ReactNode;
  aside?: ReactNode;
  as?: "h3" | "div";
  dataSlot?: string | undefined;
  className?: string | undefined;
}) {
  const Title = as;
  const heading = (
    <Title
      ref={as === "h3" ? titleRef : undefined}
      id={titleId}
      className="chat-request-title"
      tabIndex={titleTabIndex}
      aria-describedby={titleDescribedBy}
    >
      {title}
    </Title>
  );
  return (
    <div data-slot={dataSlot} className={cn("chat-request-head", className)}>
      <StatusDot tone="attention" />
      {maxTitleLines ? (
        <div className="chat-request-title-clamp">
          <Clamp
            lines={maxTitleLines}
            expandLabel="Show full request"
            variant="quiet-disclosure"
          >
            {heading}
          </Clamp>
        </div>
      ) : (
        heading
      )}
      {meta}
      {time && <span className="chat-request-age shrink-0">{time}</span>}
      {aside}
    </div>
  );
}

/**
 * Shared white-paper card for non-Alert notices above the message box (such as
 * usage readings and lost-contact notices after a restart).
 */
export function WaitingCard({
  kind,
  role = "status",
  title,
  time,
  className,
  children,
  footer,
}: {
  kind: "usage" | "notice";
  role?: "status" | "region" | "alert";
  title: ReactNode;
  time?: ReactNode;
  className?: string | undefined;
  children?: ReactNode;
  footer?: ReactNode;
}) {
  return (
    <section
      data-wait-card={kind}
      role={role}
      className={cn("chat-wait-card", className)}
    >
      <WaitingCardHead as="div" title={title} time={time} />
      {children && <div className="chat-wait-card-body">{children}</div>}
      {footer && <div className="chat-request-footer">{footer}</div>}
    </section>
  );
}
