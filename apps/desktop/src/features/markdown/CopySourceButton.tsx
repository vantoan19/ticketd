import { useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";

/** Copies Markdown or code. `compact` shows only an icon; the label stays as its accessible name and tooltip. */
export function CopySourceButton({
  source,
  label,
  compact = false,
  icon = false,
}: {
  source: string;
  label: string;
  compact?: boolean;
  /** Show the copy icon beside the visible label. */
  icon?: boolean;
}) {
  const [message, setMessage] = useState("");
  async function copy() {
    try {
      await navigator.clipboard.writeText(source);
      setMessage("Copied");
    } catch {
      setMessage("Copy unavailable. Select and copy the source instead.");
    }
  }
  return (
    <>
      <Button
        type="button"
        variant="ghost"
        size={compact ? "icon-sm" : "sm"}
        {...(compact ? { "aria-label": label, title: label } : {})}
        onClick={() => void copy()}
      >
        {compact ? (
          message === "Copied" ? (
            <DesktopIcon name="Check" />
          ) : (
            <DesktopIcon name="Copy" />
          )
        ) : (
          <>
            {icon &&
              (message === "Copied" ? (
                <DesktopIcon name="Check" />
              ) : (
                <DesktopIcon name="Copy" />
              ))}
            {label}
          </>
        )}
      </Button>
      <span role="status" className="text-muted-foreground text-xs">
        {compact && message === "Copied" ? "" : message}
      </span>
    </>
  );
}
