import type { ComponentProps, ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { cn } from "cn";
import { Slot } from "radix-ui";
import { Button } from "@/components/ui/button";
import "./popover-footer.css";

function hasSlotContent(node: ReactNode): boolean {
  return node !== undefined && node !== null && node !== false;
}

/**
 * Full-bleed `1px --group-hairline` footer for popovers.
 *
 * - `default` / `card`: stacks edge-to-edge 36px `PopoverFooterRow` destination
 *   links.
 * - `actions` (selected automatically whenever `leading` or `trailing` is
 *   passed): renders the transparent F2 Edge-to-Edge Hairline horizontal action
 *   bar (`10px 16px` padding, bottom-left `leading`, bottom-right `trailing`).
 */
export function PopoverFooter({
  className,
  variant = "default",
  leading,
  trailing,
  children,
  ...props
}: ComponentProps<"div"> & {
  variant?: "default" | "card" | "actions";
  /** Optional bottom-left slot for quiet utilities, links, compact icon utilities, or isolated destructive escapes. */
  leading?: ReactNode;
  /** Optional bottom-right slot for secondary and primary commit actions. */
  trailing?: ReactNode;
}) {
  const hasSlotProp = leading !== undefined || trailing !== undefined;
  const resolvedVariant =
    variant === "actions" || hasSlotProp ? "actions" : variant;
  const hasLeading = hasSlotContent(leading);
  const trailingContent =
    trailing !== undefined
      ? trailing
      : resolvedVariant === "actions"
        ? children
        : undefined;
  const hasTrailing = hasSlotContent(trailingContent);

  return (
    <div
      data-slot="popover-footer"
      data-variant={resolvedVariant}
      className={cn("ui-popover-footer", className)}
      {...props}
    >
      {resolvedVariant === "actions" ? (
        <>
          {hasLeading && (
            <div
              data-slot="popover-footer-leading"
              className="ui-footer-leading"
            >
              {leading}
            </div>
          )}
          {hasTrailing && (
            <div
              data-slot="popover-footer-trailing"
              className="ui-footer-trailing"
            >
              {trailingContent}
            </div>
          )}
        </>
      ) : (
        children
      )}
    </div>
  );
}

export function PopoverFooterRow({
  children,
  external,
  action = false,
  asChild = false,
  ...props
}: ComponentProps<typeof Button> & {
  external?: boolean;
  /** Runs an action here without opening a destination. */
  action?: boolean;
}) {
  return (
    <Button
      type={asChild ? undefined : "button"}
      variant="ghost"
      size="popover-row"
      asChild={asChild}
      {...props}
    >
      {asChild ? (
        <Slot.Slottable child={children}>
          {(label) => <span className="ui-popover-footer-label">{label}</span>}
        </Slot.Slottable>
      ) : (
        <span className="ui-popover-footer-label">{children}</span>
      )}
      {!action && (
        <DesktopIcon
          name={external ? "ArrowUpRight" : "ChevronRight"}
          size="inherit"
        />
      )}
    </Button>
  );
}
