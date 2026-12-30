import { useLayoutEffect, useRef } from "react";
import { Button } from "@/components/ui/button";
import { FailureState } from "@/components/ui/failure-alert";
import { Tooltip } from "@/components/ui/tooltip";
import type { HtmlStageCommands } from "@/features/attachments/HtmlStage";
import { openHtmlFindShortcut } from "@/features/attachments/html-preview-keys";
import { PreviewStage } from "@/features/attachments/PreviewStage";
import {
  exportFile,
  openBlocked,
  storedBlocked,
} from "@/features/attachments/preview-actions";
import { usePreview } from "@/features/attachments/use-attachment-preview";
import { useHistoricalPreview } from "@/features/attachments/use-historical-preview";
import { attachments } from "@/lib/api/attachments";
import { homeRelative, withoutVerbatim } from "@/lib/paths";
import "@/features/attachments/attachment-preview.css";
import type { OwnerTab } from "./owner-tabs";

/** Read-only attachment preview stage shared by Ticket and Plan File tabs. */
export function AttachmentTabStage({
  tab,
  active,
}: {
  tab: Extract<OwnerTab, { kind: "attachment" }>;
  active: boolean;
}) {
  const current = usePreview(tab.target, undefined, active, {
    currentRequired: false,
  });
  const preview = useHistoricalPreview(current, current.pinned, active);
  const { file, busy } = preview;
  const stage = useRef<HTMLDivElement>(null);
  const htmlCommands = useRef<HtmlStageCommands>(null);
  const dismissTextFind = useRef<() => boolean>(null);

  useLayoutEffect(() => {
    if (!active) return;
    const host = stage.current?.closest("[data-main-tabs-stage]");
    const dismissReaderLayer = (event: Event) => {
      if (htmlCommands.current?.handleEscape() || dismissTextFind.current?.()) {
        event.preventDefault();
      }
    };
    host?.addEventListener("ticketd:inspector-escape", dismissReaderLayer);
    return () =>
      host?.removeEventListener("ticketd:inspector-escape", dismissReaderLayer);
  }, [active]);

  return (
    <div
      className="main-tab-file-stage"
      onKeyDown={(event) => {
        if (event.defaultPrevented) return;
        if (event.key === "Escape" && !event.nativeEvent.isComposing) {
          if (htmlCommands.current?.handleEscape()) event.preventDefault();
          return;
        }
        openHtmlFindShortcut(event, htmlCommands.current);
      }}
    >
      {file && (
        <div className="main-tab-file-toolbar">
          {(() => {
            const filePath =
              file.kind === "external_reference"
                ? homeRelative(withoutVerbatim(file.locator))
                : file.original_filename || file.display_name;
            return (
              <Tooltip content={filePath} overflowOnly>
                <span className="main-tab-file-path">
                  {(() => {
                    const cut = Math.max(
                      filePath.lastIndexOf("/"),
                      filePath.lastIndexOf("\\"),
                    );
                    return cut < 0 ? (
                      filePath
                    ) : (
                      <>
                        <span className="main-tab-file-dir">
                          {filePath.slice(0, cut + 1)}
                        </span>
                        {filePath.slice(cut + 1)}
                      </>
                    );
                  })()}
                </span>
              </Tooltip>
            );
          })()}
          <div className="main-tab-file-actions">
            <Button
              type="button"
              variant="ghost"
              size="compact"
              disabled={busy || openBlocked(preview) !== null}
              onClick={() =>
                void preview.action("open the file", () =>
                  attachments.open(file.id),
                )
              }
            >
              Open externally
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="compact"
              disabled={busy || storedBlocked(preview) !== null}
              onClick={() => exportFile(preview, file)}
            >
              Export…
            </Button>
          </div>
        </div>
      )}
      {preview.error && preview.info && !preview.awaited && (
        <FailureState failure={preview.error} />
      )}
      <PreviewStage
        stageRef={stage}
        stageTabIndex={0}
        preview={preview}
        htmlStageCommands={htmlCommands}
        dismissTextFind={dismissTextFind}
        htmlPreviewActive={active}
        onHtmlEscape={() => {
          stage.current?.dispatchEvent(
            new KeyboardEvent("keydown", {
              key: "Escape",
              bubbles: true,
              cancelable: true,
            }),
          );
        }}
        renaming={false}
        onReplace={undefined}
        onRestoreBackup={undefined}
        onChanged={undefined}
      />
    </div>
  );
}
