import * as React from "react";
import { cn } from "cn";
import { Switch as SwitchPrimitive } from "radix-ui";
import "./fields.css";

function Switch({
  className,
  size = "default",
  ...props
}: React.ComponentProps<typeof SwitchPrimitive.Root> & {
  /** "compact" is the small switch of an Automation's editor and its agent. */
  size?: "default" | "compact";
}) {
  const compact = size === "compact";
  return (
    <SwitchPrimitive.Root
      data-slot="switch"
      data-size={size}
      className={cn(
        "group inline-flex shrink-0 items-center justify-center outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-2 focus-visible:outline-(--ring) disabled:cursor-not-allowed",
        compact ? "h-7 w-8 min-w-8" : "h-5 w-9",
        className,
      )}
      {...props}
    >
      <span
        data-slot="switch-track"
        className={cn(
          "pointer-events-none inline-flex shrink-0 items-center rounded-full bg-(--recessed) p-0.5 group-data-[state=checked]:bg-(--primary) group-data-[state=checked]:shadow-none",
          compact
            ? "h-4.5 w-7.5 shadow-[0_0_0_1px_var(--input)]"
            : "h-5 w-9 shadow-[0_0_0_1px_var(--control-boundary)]",
        )}
      >
        <SwitchPrimitive.Thumb
          data-slot="switch-thumb"
          className={cn(
            "pointer-events-none block rounded-full bg-(--control-boundary) data-[state=checked]:bg-(--primary-foreground)",
            compact
              ? "size-3.5 data-[state=checked]:translate-x-3"
              : "size-4 shadow-(--shadow-small) data-[state=checked]:translate-x-4",
          )}
        />
      </span>
    </SwitchPrimitive.Root>
  );
}

export { Switch };
