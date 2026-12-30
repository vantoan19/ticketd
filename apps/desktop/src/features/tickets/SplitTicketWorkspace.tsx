import {
  useEffect,
  useLayoutEffect,
  useRef,
  type ReactNode,
  type RefObject,
} from "react";
import {
  Group as ResizablePrimitiveGroup,
  useDefaultLayout,
  useGroupRef,
  usePanelRef,
  type Layout,
} from "react-resizable-panels";
import { cn } from "cn";
import { ResizableHandle, ResizablePanel } from "@/components/ui/resizable";
import { setLayoutWhenReady } from "@/features/tickets/set-layout-when-ready";
import type {
  PaneArrival,
  PaneLeaving,
  PaneMode,
} from "@/features/tickets/use-pane-motion";
import { usePaneWidths } from "@/features/tickets/use-pane-widths";

const DETAIL_PANEL_STYLE = {
  display: "flex",
  flexDirection: "column",
  overflow: "clip",
} as const;
const BOARD_SPLIT: Layout = { list: 44, detail: 56 };
/** The list pane's starting width in px, by split; a Plan's holds its folded header (DESIGN.md section 10). */
const LIST_WIDTH = { inbox: 392, plan: 400, list: 360, board: 360 } as const;

export type SplitMode = keyof typeof LIST_WIDTH | "flow";

export type SplitTicketWorkspaceProps = {
  workspaceRef: RefObject<HTMLDivElement | null>;
  hidden: boolean;
  narrow: boolean;
  board: boolean;
  inboxMode: boolean;
  dependenciesOpen: boolean;
  expanded: boolean;
  narrowDetail: boolean;
  displayedSelection: string | null;
  selected: string | null;
  peek: boolean;
  chatBeside: boolean;
  besideOpen: boolean;
  besideLayout: "two" | "three" | null;
  splitMode: SplitMode;
  mode: PaneMode;
  arrival: PaneArrival | null;
  leaving: PaneLeaving | null;
  listContent: ReactNode;
  detailContent: ReactNode;
  besideContent: ReactNode;
};

/**
 * Resizable multi-pane ticket workspace loaded on first ticket/split selection
 * so `react-resizable-panels` stays out of unselected cold-start JS.
 */
export function SplitTicketWorkspace({
  workspaceRef,
  hidden,
  narrow,
  board,
  inboxMode,
  dependenciesOpen,
  expanded,
  narrowDetail,
  displayedSelection,
  selected,
  peek,
  chatBeside,
  besideOpen,
  besideLayout,
  splitMode,
  mode,
  arrival,
  leaving,
  listContent,
  detailContent,
  besideContent,
}: SplitTicketWorkspaceProps) {
  const listSplit = useDefaultLayout({
    // Versioned: layouts saved by earlier builds (468px list) must not override
    // the 360px default.
    id: "ticketd.workspace.v3",
  });
  const boardSplit = useDefaultLayout({ id: "ticketd.workspace.board.v1" });
  const inboxSplit = useDefaultLayout({ id: "ticketd.workspace.inbox.v1" });
  const planSplit = useDefaultLayout({ id: "ticketd.workspace.plan.v1" });
  const flowSplit = useDefaultLayout({ id: "ticketd.workspace.flow.v1" });
  const groupRef = useGroupRef();
  const listPanelRef = usePanelRef();
  const detailPanelRef = usePanelRef();
  const activeSplit = useRef<SplitMode>(splitMode);
  const splitLayouts = useRef<{
    list: Layout | undefined;
    plan: Layout | undefined;
    flow: Layout | undefined;
    inbox: Layout | undefined;
    board: Layout;
  }>({
    list: listSplit.defaultLayout,
    plan: planSplit.defaultLayout,
    flow: flowSplit.defaultLayout,
    inbox: inboxSplit.defaultLayout,
    board: boardSplit.defaultLayout ?? BOARD_SPLIT,
  });

  // Apply each split mode's width when entering split mode or changing modes
  // while split. Use useEffect so panel constraints (e.g. removing list's
  // 480px cap for Flow) are already registered with the panel group.
  const wasSplit = useRef(false);
  useEffect(() => {
    const active =
      mode === "split" && !narrow && !board && !chatBeside && !besideOpen;
    if (!active) {
      activeSplit.current = splitMode;
      wasSplit.current = false;
      return;
    }
    if (wasSplit.current && activeSplit.current === splitMode) return;
    activeSplit.current = splitMode;
    wasSplit.current = true;
    const layout = splitLayouts.current[splitMode];
    let cancel = () => {};
    const apply = () => {
      cancel();
      if (layout) cancel = setLayoutWhenReady(groupRef, layout);
      else if (splitMode === "flow") detailPanelRef.current?.resize(520);
      else listPanelRef.current?.resize(LIST_WIDTH[splitMode]);
    };
    apply();
    if (splitMode !== "flow") return () => cancel();
    // Removing #list's 480px maxSize re-registers the panel in Group on the
    // following render; re-apply once that commit has updated constraints.
    const frame = window.requestAnimationFrame(apply);
    return () => {
      window.cancelAnimationFrame(frame);
      cancel();
    };
  }, [
    mode,
    narrow,
    board,
    chatBeside,
    besideOpen,
    splitMode,
    groupRef,
    listPanelRef,
    detailPanelRef,
  ]);

  // Opening a third pane: the list keeps its width and the two tickets share
  // the rest, so the ticket being read stays on the left of the new one.
  useEffect(() => {
    if (besideLayout !== "three") return;
    const width = workspaceRef.current?.clientWidth ?? 0;
    if (width <= 0) return;
    const list = Math.min(
      LIST_WIDTH[splitMode as keyof typeof LIST_WIDTH] ?? 360,
      480,
    );
    const each = ((width - list) / 2 / width) * 100;
    // The beside pane registers a frame after it mounts.
    return setLayoutWhenReady(groupRef, {
      list: (list / width) * 100,
      detail: each,
      beside: each,
    });
  }, [besideLayout, splitMode, groupRef, workspaceRef]);

  // A pane that stays for its exit is out of the panel library's layout, so it
  // is placed over the others at the width it had. That width is the one it had
  // beside the other pane: by the time this commit's effects run the layout has
  // already changed, and the panel library reports the whole group.
  const paneWidths = usePaneWidths(workspaceRef, mode);
  useLayoutEffect(() => {
    if (!leaving || leaving.from !== "split" || narrow || board) return;
    const width = paneWidths.current[leaving.pane];
    if (width === null) return;
    const host = workspaceRef.current;
    host?.style.setProperty("--pane-leaving-width", `${width}px`);
    return () => void host?.style.removeProperty("--pane-leaving-width");
  }, [leaving, narrow, board, paneWidths, workspaceRef]);

  return (
    <ResizablePrimitiveGroup
      data-slot="resizable-panel-group"
      orientation="horizontal"
      resizeTargetMinimumSize={{ fine: 8, coarse: 44 }}
      // The split handle is hidden here; left enabled, the panel library still
      // claims presses nearby, which stopped the sidebar's New menu from opening.
      disabled={
        narrow ||
        expanded ||
        !displayedSelection ||
        peek ||
        chatBeside ||
        besideLayout === "two"
      }
      className={cn(
        "flex h-full w-full aria-[orientation=vertical]:flex-col",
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
      groupRef={groupRef}
      defaultLayout={
        splitMode === "inbox"
          ? inboxSplit.defaultLayout
          : splitMode === "board"
            ? (boardSplit.defaultLayout ?? BOARD_SPLIT)
            : splitMode === "flow"
              ? flowSplit.defaultLayout
              : splitMode === "plan"
                ? planSplit.defaultLayout
                : listSplit.defaultLayout
      }
      onLayoutChanged={(layout, meta) => {
        const current = activeSplit.current;
        // Only real drag resizes persist a split width; full-width modes
        // and mode transitions must not overwrite another mode's default.
        if (meta.isUserInteraction && !besideOpen) {
          splitLayouts.current[current] = meta.requestedLayout ?? layout;
          (current === "inbox"
            ? inboxSplit
            : current === "board"
              ? boardSplit
              : current === "flow"
                ? flowSplit
                : current === "plan"
                  ? planSplit
                  : listSplit
          ).onLayoutChanged(layout, meta);
        }
      }}
      hidden={hidden}
    >
      <ResizablePanel
        id="list"
        panelRef={listPanelRef}
        // A narrower window takes the room from the ticket, so the
        // list keeps the width it was designed or dragged to.
        groupResizeBehavior="preserve-pixel-size"
        minSize={inboxMode ? 360 : 300}
        maxSize={
          !inboxMode &&
          !board &&
          !dependenciesOpen &&
          selected &&
          !narrow &&
          !expanded
            ? 480
            : undefined
        }
        defaultSize={splitMode === "flow" ? undefined : LIST_WIDTH[splitMode]}
      >
        <div style={{ display: "contents" }}>{listContent}</div>
      </ResizablePanel>
      <ResizableHandle
        overlay
        primary
        aria-label="Resize ticket list"
      />
      <ResizablePanel
        id="detail"
        panelRef={detailPanelRef}
        minSize={besideOpen ? 440 : 520}
        // The panel library makes its content box `overflow: auto` with an
        // auto height, so a percentage-height child never gets a bound and the
        // wheel scrolls nothing. Bound it here; `.detail-scroll` is the scroller.
        style={DETAIL_PANEL_STYLE}
      >
        {detailContent}
      </ResizablePanel>
      {besideContent && (
        <>
          <ResizableHandle overlay aria-label="Resize opened ticket" />
          <ResizablePanel id="beside" minSize={440} style={DETAIL_PANEL_STYLE}>
            {besideContent}
          </ResizablePanel>
        </>
      )}
    </ResizablePrimitiveGroup>
  );
}
