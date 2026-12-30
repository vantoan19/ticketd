import * as React from "react";
import { cn } from "cn";
import { Slot } from "radix-ui";
import "./card.css";

type Props = React.ComponentProps<"div"> & { asChild?: boolean };

/**
 * The elevated surface for content that has an owner or a boundary: an
 * external source's description or comment, a settings group, a project.
 * Compose `CardHeader` (a 40px band), `CardBody` and `CardFooter`; `asChild`
 * lends a part's look to the element that carries its landmark or label.
 */
function Card({
  variant = "default",
  className,
  asChild = false,
  ...props
}: Props & {
  variant?:
    | "default"
    | "well"
    | "slot"
    | "lift"
    | "board"
    | "triage"
    | "composer"
    | "summary";
}) {
  const Comp = asChild ? Slot.Root : "div";
  return (
    <Comp
      data-slot="card"
      data-variant={variant}
      className={cn("ui-card", `ui-card-${variant}`, className)}
      {...props}
    />
  );
}
/** The band that names the card: its title or owner at the start, actions at the end. */
function CardHeader({ className, asChild = false, ...props }: Props) {
  const Comp = asChild ? Slot.Root : "div";
  return (
    <Comp
      data-slot="card-header"
      className={cn("ui-card-header", className)}
      {...props}
    />
  );
}
function CardBody({ className, asChild = false, ...props }: Props) {
  const Comp = asChild ? Slot.Root : "div";
  return (
    <Comp
      data-slot="card-body"
      className={cn("ui-card-body", className)}
      {...props}
    />
  );
}
function hasSlotContent(node: React.ReactNode): boolean {
  return node !== undefined && node !== null && node !== false;
}

/**
 * Transparent Edge-to-Edge Hairline footer strip (`1px --group-hairline`).
 * Pass `leading` (bottom-left) and/or `trailing` (bottom-right) for the shared
 * F2 action layout, or plain `children` for simple metadata/summary text.
 */
function CardFooter({
  className,
  asChild = false,
  size = "compact",
  leading,
  trailing,
  children,
  ...props
}: Props & {
  /** `compact` (10px 16px) for summary cards, `wide` (11px 20px) for wide cards,
   * and `tray` (6px 8px 4px) below an inset sheet that provides its own divider. */
  size?: "compact" | "wide" | "tray";
  /** Optional bottom-left slot for quiet utilities, links, switches, or isolated destructive escapes. */
  leading?: React.ReactNode;
  /** Optional bottom-right slot for secondary and primary commit actions. */
  trailing?: React.ReactNode;
}) {
  const Comp = asChild ? Slot.Root : "div";
  const hasSlotProp = leading !== undefined || trailing !== undefined;
  const hasLeading = hasSlotContent(leading);
  const trailingContent = trailing !== undefined ? trailing : children;
  const hasTrailing = hasSlotContent(trailingContent);

  return (
    <Comp
      data-slot="card-footer"
      data-size={size}
      className={cn("ui-card-footer", className)}
      {...props}
    >
      {!asChild && hasSlotProp ? (
        <>
          {hasLeading && (
            <div data-slot="card-footer-leading" className="ui-footer-leading">
              {leading}
            </div>
          )}
          {hasTrailing && (
            <div
              data-slot="card-footer-trailing"
              className="ui-footer-trailing"
            >
              {trailingContent}
            </div>
          )}
        </>
      ) : (
        children
      )}
    </Comp>
  );
}

export { Card, CardHeader, CardBody, CardFooter };
