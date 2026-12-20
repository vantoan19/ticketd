import { PanelRightOpen } from "lucide-react";
import { useEffect } from "react";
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
            <IconButton
              type="button"
              label="Move to Chat, ticket or Plan…"
              size="icon-compact"
              disabled={!url}
              onClick={() =>
                void scratch.requestMove({ url, windowLabel }).catch(() => {})
              }
            >
              <PanelRightOpen aria-hidden="true" />
            </IconButton>
          )}
        />
      </div>
    </TooltipProvider>
  );
}
