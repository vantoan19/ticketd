import * as React from "react";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";

const buttonIn = (anchor: HTMLElement) =>
  anchor.querySelector<HTMLElement>("button");

/**
 * A button that shows only an icon. `label` is required: it is the accessible
 * name and the tooltip that appears on hover and keyboard focus (never on
 * focus returned by a closing menu or dialog). It also works as the child of a
 * menu or popover trigger (`asChild`). `shortcut`, when given, follows the
 * label in the tooltip as Kbd chips ("New ticket  C"); pair it with
 * `aria-keyshortcuts` for assistive technology. The label opens below the
 * button, or on the region's side (TooltipSide: right in the sidebar);
 * `tooltipSide` overrides both, for an icon button inside a row (top).
 */
function IconButton({
  label,
  tooltipLabel = label,
  variant = "ghost",
  size = "icon-sm",
  shortcut,
  tooltipSide,
  tooltipWhenDisabled = false,
  ...props
}: Omit<React.ComponentProps<typeof Button>, "aria-label" | "children"> & {
  label: string;
  tooltipLabel?: string;
  shortcut?: string | string[];
  tooltipSide?: "top" | "right" | "bottom" | "left";
  /** Keeps the hover label available while a native button is disabled. */
  tooltipWhenDisabled?: boolean;
  children: React.ReactNode;
}) {
  const button = (
    <Button
      aria-label={label}
      data-icon-action=""
      variant={variant}
      size={size}
      {...props}
    />
  );
  return (
    <Tooltip
      content={tooltipLabel}
      // Icon buttons live in headers and toolbars, whose labels open below.
      fallbackSide="bottom"
      {...(shortcut !== undefined && { shortcut })}
      {...(tooltipSide && { side: tooltipSide })}
      {...(tooltipWhenDisabled && { focusTarget: buttonIn })}
    >
      {tooltipWhenDisabled ? (
        <span className="inline-flex">{button}</span>
      ) : (
        button
      )}
    </Tooltip>
  );
}

export { IconButton };
