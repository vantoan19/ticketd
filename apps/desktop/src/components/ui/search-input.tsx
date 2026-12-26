import * as React from "react";
import { cn } from "cn";
import { IconButton } from "@/components/ui/icon-button";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Input } from "@/components/ui/input";
import "./patterns.css";

/**
 * A search field: a leading 16px icon inside, a trailing clear button (never
 * the native ⊗) and a fixed width that never shrinks as results change.
 * `size="sm"` is 32px for toolbars and popovers, `default` 40px for dialogs;
 * `fill` takes the free width up to 360px (a pane header). The placeholder is
 * "Search {things}…". Escape clears a value, then leaves the field to the
 * caller (`onKeyDown`). A `count` of matches sits before the clear button, which `clearable={false}`
 * leaves out where Escape is the way out.
 */
function SearchInput({
  value,
  onValueChange,
  size = "sm",
  variant = "default",
  fill = false,
  count,
  clearable = true,
  clearIconSize = variant === "filled" ? 16 : 14,
  className,
  onKeyDown,
  ...props
}: Omit<React.ComponentProps<"input">, "size" | "value" | "type"> & {
  value: string;
  onValueChange: (value: string) => void;
  size?: "sm" | "default";
  /** `filled` is a 28px field with no outline, with a 14px icon, for a title row or a list pane. */
  variant?: "default" | "filled";
  fill?: boolean;
  /** How many things match, shown inside the field before the clear button. */
  count?: number | string | undefined;
  /** Show the clear button. Escape clears either way. */
  clearable?: boolean;
  clearIconSize?: 14 | 16;
}) {
  const input = React.useRef<HTMLInputElement>(null);
  return (
    <span
      data-slot="search-input"
      data-fill={fill || undefined}
      data-variant={variant === "default" ? undefined : variant}
      className={cn("ui-search-input", className)}
    >
      <DesktopIcon name="Search" size={variant === "filled" ? 14 : 16} />
      <Input
        ref={input}
        type="search"
        autoComplete="off"
        spellCheck={false}
        className={size === "sm" ? "h-8" : undefined}
        value={value}
        onChange={(event) => onValueChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape" && value) {
            event.preventDefault();
            event.stopPropagation();
            onValueChange("");
            return;
          }
          onKeyDown?.(event);
        }}
        {...props}
      />
      {value && count !== undefined && (
        <Count data-slot="search-count">{count}</Count>
      )}
      {value && clearable && (
        <IconButton
          type="button"
          data-slot="search-clear"
          label="Clear search"
          size={variant === "filled" ? "icon-control" : "icon-xs"}
          onClick={() => {
            onValueChange("");
            input.current?.focus();
          }}
        >
          <DesktopIcon name="X" size={clearIconSize} />
        </IconButton>
      )}
    </span>
  );
}

export { SearchInput };
