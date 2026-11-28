import type { ComponentProps } from "react";
import { ArrowUpRight, ChevronRight } from "lucide-react";
import { cn } from "cn";
import { Button } from "@/components/ui/button";
import "./popover-footer.css";

export function PopoverFooter({ className, ...props }: ComponentProps<"div">) {
  return <div className={cn("ui-popover-footer", className)} {...props} />;
}

export function PopoverFooterRow({
  children,
  className,
  external,
  ...props
}: ComponentProps<typeof Button> & { external?: boolean }) {
  const End = external ? ArrowUpRight : ChevronRight;
  return (
    <Button
      type="button"
      variant="ghost"
      size="card"
      className={cn("ui-popover-footer-row", className)}
      {...props}
    >
      <span>{children}</span>
      <End aria-hidden="true" />
    </Button>
  );
}
