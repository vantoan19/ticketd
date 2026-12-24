import { useRef, type ComponentProps } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import type { MarkdownExportSource } from "@/lib/api/portable-export";
import { useMarkdownExport } from "./use-markdown-export";

export function ExportMarkdownButton({
  source,
  compact = false,
  size,
  label = "Export Markdown with files",
}: {
  source: MarkdownExportSource | (() => MarkdownExportSource);
  compact?: boolean;
  size?: ComponentProps<typeof IconButton>["size"];
  label?: string;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const { run, busy, element } = useMarkdownExport(source, trigger);
  return (
    <>
      {compact ? (
        <IconButton
          ref={trigger}
          type="button"
          {...(size && { size })}
          label={label}
          disabled={busy}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => void run()}
        >
          <DesktopIcon name="Download" />
        </IconButton>
      ) : (
        <Button
          ref={trigger}
          type="button"
          size="sm"
          variant="ghost"
          aria-label={label}
          disabled={busy}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => void run()}
        >
          <DesktopIcon name="Download" />
          {busy ? "Exporting…" : label}
        </Button>
      )}
      {element}
    </>
  );
}
