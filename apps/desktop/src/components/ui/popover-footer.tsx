import type { ComponentProps } from "react";
import { ArrowUpRight, ChevronRight } from "lucide-react";
import { cn } from "cn";
import { Slot } from "radix-ui";
import { Button } from "@/components/ui/button";
import "./popover-footer.css";

export function PopoverFooter({
  className,
  variant = "default",
  ...props
}: ComponentProps<"div"> & { variant?: "default" | "card" }) {
  return (
    <div
      data-slot="popover-footer"
      data-variant={variant}
      className={cn("ui-popover-footer", className)}
      {...props}
    />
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
  const End = external ? ArrowUpRight : ChevronRight;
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
      {!action && <End aria-hidden="true" />}
    </Button>
  );
}
