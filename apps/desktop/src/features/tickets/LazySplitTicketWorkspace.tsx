import { cn } from "cn";
import { lazyView } from "@/app/lazy-view";
import type { SplitTicketWorkspaceProps } from "./SplitTicketWorkspace";

const LIST_PANEL_FALLBACK_STYLE = {
  flex: "1 1 0",
  minWidth: 0,
  display: "flex",
  flexDirection: "column",
} as const;

function SplitTicketWorkspaceFallback({
  hidden,
  narrow,
  board,
  expanded,
  narrowDetail,
  displayedSelection,
  peek,
  chatBeside,
  besideLayout,
  arrival,
  leaving,
  listContent,
  detailContent,
}: SplitTicketWorkspaceProps) {
  return (
    <div
      className={cn(
        "ticket-workspace",
        expanded && "expanded",
        narrowDetail && "narrow-detail",
        board && "board-layout",
        !displayedSelection && "unselected",
      )}
      data-narrow={narrow || undefined}
      data-chat-beside={chatBeside || undefined}
      data-ticket-beside={besideLayout ?? undefined}
      data-peek={peek || undefined}
      data-pane-arrival={arrival ?? undefined}
      data-pane-leaving={leaving?.pane}
      hidden={hidden}
    >
      <div id="list" style={LIST_PANEL_FALLBACK_STYLE}>
        <div style={{ display: "contents" }}>{listContent}</div>
      </div>
      <div id="detail" style={{ display: "none" }}>
        {detailContent}
      </div>
    </div>
  );
}

export const LazySplitTicketWorkspace = lazyView(
  () =>
    import("./SplitTicketWorkspace").then(
      (module) => module.SplitTicketWorkspace,
    ),
  SplitTicketWorkspaceFallback,
);
