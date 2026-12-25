import { PanelLeftOpen, X } from "@/features/tabs/icons";
import { useEffect } from "react";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useBrowserClient } from "@/lib/api/browser";
import { useScratchBrowserClient } from "@/lib/api/scratch-browser";
import { formatBrowserTabTitle } from "../tab-targets";
import { BrowserTabView } from "./BrowserTabView";

/**
 * A scratch Browser window: one page in a small standalone window, owned by
 * no Chat, ticket or Plan. Closing the window discards the page; "Move to
 * Chat, ticket or Plan…" asks the main window where to keep it.
 */
export function ScratchBrowserApp({
  windowLabel,
  initialUrl,
  onTitleChange,
}: {
  windowLabel: string;
  initialUrl: string;
  onTitleChange?: (title: string) => void;
}) {
  const client = useBrowserClient();
  const scratch = useScratchBrowserClient();
  useEffect(() => {
    onTitleChange?.(formatBrowserTabTitle(initialUrl));
  }, [initialUrl, onTitleChange]);
  return (
    <TooltipProvider>
      <div className="scratch-browser">
        <BrowserTabView
          tabId={windowLabel}
          owner={{ kind: "scratch", id: windowLabel }}
          initialUrl={initialUrl}
          active
          closeOnUnmount
          onOpenNewTab={(url) => void client.navigate(windowLabel, url)}
          onTabChange={(change) => {
            const title = change.title?.trim();
            if (title) onTitleChange?.(title);
          }}
          toolbarAction={(url) => (
            <>
              <Button
                type="button"
                variant="ghost"
                size="compact"
                className="scratch-move"
                aria-label="Move to Chat, ticket or Plan…"
                disabled={!url}
                onClick={() =>
                  void scratch.requestMove({ url, windowLabel }).catch(() => {})
                }
              >
                <span className="scratch-move-icon">
                  <PanelLeftOpen aria-hidden="true" />
                </span>
                <span>Move to…</span>
              </Button>
              <IconButton
                type="button"
                label="Close browser window"
                size="icon-compact"
                onClick={() => void scratch.close(windowLabel).catch(() => {})}
              >
                <X aria-hidden="true" />
              </IconButton>
            </>
          )}
        />
      </div>
    </TooltipProvider>
  );
}
