import type { ComponentProps, ReactNode } from "react";
import { Check, Copy } from "lucide-react";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import {
  ariaKeyShortcuts,
  shortcutLabel,
  type ShortcutId,
} from "@/lib/shortcuts";
import { useCopy } from "@/components/ui/use-copy";

/**
 * Copies `text`. The icon turns into a check for 2s and the tooltip reads
 * "Copied"; a failure shows in the tooltip. `label` names what is copied
 * ("Copy path", never the path itself). `icon` replaces the copy glyph where
 * another names the thing better (a link for "Copy link"). Menu items that
 * copy post to the status line instead.
 */
export function CopyButton({
  text,
  label,
  caption,
  iconCaption,
  subject,
  icon,
  className,
  shortcutId,
  size = "icon-sm",
  disabled,
  onMouseDown,
}: {
  text: string;
  label: string;
  /** Shows a text button for action rows that spell out their controls. */
  caption?: string;
  /** Optional caption for the icon button, shown by the caller’s layout. */
  iconCaption?: string;
  /**
   * What is copied, added to the accessible name only ("Copy path
   * /work/app"), so several buttons in a list stay distinct.
   */
  subject?: string;
  icon?: ReactNode;
  className?: string;
  /** The registered action, only for a copy that actually owns this key. */
  shortcutId?: ShortcutId;
  size?: ComponentProps<typeof IconButton>["size"];
  disabled?: boolean;
  onMouseDown?: ComponentProps<typeof IconButton>["onMouseDown"];
}) {
  const { copied, error, copy } = useCopy();
  // The tooltip keeps the short label; the name tells rows apart.
  const name: object = subject ? { "aria-label": `${label} ${subject}` } : {};
  const stateLabel = copied ? "Copied" : error ? "Copy unavailable" : label;
  const glyph = copied ? <Check aria-hidden /> : (icon ?? <Copy aria-hidden />);
  const buttonProps = {
    type: "button" as const,
    ...name,
    ...(shortcutId && { "aria-keyshortcuts": ariaKeyShortcuts(shortcutId) }),
    className,
    disabled,
    "data-copied": copied ? "" : undefined,
    onMouseDown,
    // useCopy names what is copied ("path"), not the button ("Copy path").
    onClick: () => void copy(label.replace(/^copy\s+/i, ""), text),
  };
  return (
    <>
      {caption ? (
        <Tooltip content={error || null}>
          <Button
            variant="ghost"
            size="compact-caption"
            aria-label={stateLabel}
            {...buttonProps}
          >
            {glyph} {copied ? "Copied" : caption}
          </Button>
        </Tooltip>
      ) : (
        <IconButton
          size={size}
          label={stateLabel}
          {...(shortcutId &&
            !copied &&
            !error && {
              shortcut: shortcutLabel(shortcutId),
            })}
          {...buttonProps}
        >
          {glyph}
          {iconCaption && (
            <span data-slot="copy-caption" aria-hidden="true">
              {copied ? "Copied" : iconCaption}
            </span>
          )}
        </IconButton>
      )}
      <span className="sr-only" role="status">
        {copied ? "Copied" : error}
      </span>
    </>
  );
}
