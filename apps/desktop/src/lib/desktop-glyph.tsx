import { useEffect, useSyncExternalStore } from "react";
import type names from "@/assets/icons/icons.json";
import AlarmClockSvg from "@/assets/icons/svg/AlarmClock.svg?raw";
import ArchiveSvg from "@/assets/icons/svg/Archive.svg?raw";
import ArchiveArrowUpSvg from "@/assets/icons/svg/ArchiveArrowUp.svg?raw";
import ArrowUpRightSvg from "@/assets/icons/svg/ArrowUpRight.svg?raw";
import BotSvg from "@/assets/icons/svg/Bot.svg?raw";
import BoxSvg from "@/assets/icons/svg/Box.svg?raw";
import CheckSvg from "@/assets/icons/svg/Check.svg?raw";
import CheckCheckSvg from "@/assets/icons/svg/CheckCheck.svg?raw";
import ChevronDownSvg from "@/assets/icons/svg/ChevronDown.svg?raw";
import ChevronLeftSvg from "@/assets/icons/svg/ChevronLeft.svg?raw";
import ChevronRightSvg from "@/assets/icons/svg/ChevronRight.svg?raw";
import ChevronUpSvg from "@/assets/icons/svg/ChevronUp.svg?raw";
import CircleSvg from "@/assets/icons/svg/Circle.svg?raw";
import CircleAlertSvg from "@/assets/icons/svg/CircleAlert.svg?raw";
import CircleCheckSvg from "@/assets/icons/svg/CircleCheck.svg?raw";
import CircleDotSvg from "@/assets/icons/svg/CircleDot.svg?raw";
import CirclePlaySvg from "@/assets/icons/svg/CirclePlay.svg?raw";
import CircleXSvg from "@/assets/icons/svg/CircleX.svg?raw";
import CloudSvg from "@/assets/icons/svg/Cloud.svg?raw";
import Columns3Svg from "@/assets/icons/svg/Columns3.svg?raw";
import CopySvg from "@/assets/icons/svg/Copy.svg?raw";
import CornerDownRightSvg from "@/assets/icons/svg/CornerDownRight.svg?raw";
import DownloadSvg from "@/assets/icons/svg/Download.svg?raw";
import FileTextSvg from "@/assets/icons/svg/FileText.svg?raw";
import FolderSvg from "@/assets/icons/svg/Folder.svg?raw";
import FolderDashedSvg from "@/assets/icons/svg/FolderDashed.svg?raw";
import FolderOpenSvg from "@/assets/icons/svg/FolderOpen.svg?raw";
import FolderPlusSvg from "@/assets/icons/svg/FolderPlus.svg?raw";
import InboxSvg from "@/assets/icons/svg/Inbox.svg?raw";
import InfoSvg from "@/assets/icons/svg/Info.svg?raw";
import LayersSvg from "@/assets/icons/svg/Layers.svg?raw";
import ListSvg from "@/assets/icons/svg/List.svg?raw";
import ListFilterSvg from "@/assets/icons/svg/ListFilter.svg?raw";
import ListTodoSvg from "@/assets/icons/svg/ListTodo.svg?raw";
import LoaderCircleSvg from "@/assets/icons/svg/LoaderCircle.svg?raw";
import LockKeyholeSvg from "@/assets/icons/svg/LockKeyhole.svg?raw";
import MenuSvg from "@/assets/icons/svg/Menu.svg?raw";
import MessageSquarePlusSvg from "@/assets/icons/svg/MessageSquarePlus.svg?raw";
import MessageSquareWarningSvg from "@/assets/icons/svg/MessageSquareWarning.svg?raw";
import MessagesSquareSvg from "@/assets/icons/svg/MessagesSquare.svg?raw";
import MinusSvg from "@/assets/icons/svg/Minus.svg?raw";
import NetworkSvg from "@/assets/icons/svg/Network.svg?raw";
import PanelLeftSvg from "@/assets/icons/svg/PanelLeft.svg?raw";
import PanelLeftCloseSvg from "@/assets/icons/svg/PanelLeftClose.svg?raw";
import PanelLeftOpenSvg from "@/assets/icons/svg/PanelLeftOpen.svg?raw";
import PanelRightSvg from "@/assets/icons/svg/PanelRight.svg?raw";
import PencilSvg from "@/assets/icons/svg/Pencil.svg?raw";
import PlusSvg from "@/assets/icons/svg/Plus.svg?raw";
import RefreshCwSvg from "@/assets/icons/svg/RefreshCw.svg?raw";
import RotateCwSvg from "@/assets/icons/svg/RotateCw.svg?raw";
import Rows3Svg from "@/assets/icons/svg/Rows3.svg?raw";
import SearchSvg from "@/assets/icons/svg/Search.svg?raw";
import SearchXSvg from "@/assets/icons/svg/SearchX.svg?raw";
import SettingsSvg from "@/assets/icons/svg/Settings.svg?raw";
import Settings2Svg from "@/assets/icons/svg/Settings2.svg?raw";
import SquareSvg from "@/assets/icons/svg/Square.svg?raw";
import SquarePenSvg from "@/assets/icons/svg/SquarePen.svg?raw";
import SquareTerminalSvg from "@/assets/icons/svg/SquareTerminal.svg?raw";
import TagSvg from "@/assets/icons/svg/Tag.svg?raw";
import TicketSvg from "@/assets/icons/svg/Ticket.svg?raw";
import TrashSvg from "@/assets/icons/svg/Trash.svg?raw";
import TriangleAlertSvg from "@/assets/icons/svg/TriangleAlert.svg?raw";
import WhiteboardSvg from "@/assets/icons/svg/Whiteboard.svg?raw";
import WorkflowSvg from "@/assets/icons/svg/Workflow.svg?raw";
import XSvg from "@/assets/icons/svg/X.svg?raw";

/** Cold-start drawings kept eager for synchronous frame-1 rendering. */
const coreDrawings: Record<string, string> = {
  "svg/AlarmClock.svg": AlarmClockSvg,
  "svg/Archive.svg": ArchiveSvg,
  "svg/ArchiveArrowUp.svg": ArchiveArrowUpSvg,
  "svg/ArrowUpRight.svg": ArrowUpRightSvg,
  "svg/Bot.svg": BotSvg,
  "svg/Box.svg": BoxSvg,
  "svg/Check.svg": CheckSvg,
  "svg/CheckCheck.svg": CheckCheckSvg,
  "svg/ChevronDown.svg": ChevronDownSvg,
  "svg/ChevronLeft.svg": ChevronLeftSvg,
  "svg/ChevronRight.svg": ChevronRightSvg,
  "svg/ChevronUp.svg": ChevronUpSvg,
  "svg/Circle.svg": CircleSvg,
  "svg/CircleAlert.svg": CircleAlertSvg,
  "svg/CircleCheck.svg": CircleCheckSvg,
  "svg/CircleDot.svg": CircleDotSvg,
  "svg/CirclePlay.svg": CirclePlaySvg,
  "svg/CircleX.svg": CircleXSvg,
  "svg/Cloud.svg": CloudSvg,
  "svg/Columns3.svg": Columns3Svg,
  "svg/Copy.svg": CopySvg,
  "svg/CornerDownRight.svg": CornerDownRightSvg,
  "svg/Download.svg": DownloadSvg,
  "svg/FileText.svg": FileTextSvg,
  "svg/Folder.svg": FolderSvg,
  "svg/FolderDashed.svg": FolderDashedSvg,
  "svg/FolderOpen.svg": FolderOpenSvg,
  "svg/FolderPlus.svg": FolderPlusSvg,
  "svg/Inbox.svg": InboxSvg,
  "svg/Info.svg": InfoSvg,
  "svg/Layers.svg": LayersSvg,
  "svg/List.svg": ListSvg,
  "svg/ListFilter.svg": ListFilterSvg,
  "svg/ListTodo.svg": ListTodoSvg,
  "svg/LoaderCircle.svg": LoaderCircleSvg,
  "svg/LockKeyhole.svg": LockKeyholeSvg,
  "svg/Menu.svg": MenuSvg,
  "svg/MessageSquarePlus.svg": MessageSquarePlusSvg,
  "svg/MessageSquareWarning.svg": MessageSquareWarningSvg,
  "svg/MessagesSquare.svg": MessagesSquareSvg,
  "svg/Minus.svg": MinusSvg,
  "svg/Network.svg": NetworkSvg,
  "svg/PanelLeft.svg": PanelLeftSvg,
  "svg/PanelLeftClose.svg": PanelLeftCloseSvg,
  "svg/PanelLeftOpen.svg": PanelLeftOpenSvg,
  "svg/PanelRight.svg": PanelRightSvg,
  "svg/Pencil.svg": PencilSvg,
  "svg/Plus.svg": PlusSvg,
  "svg/RefreshCw.svg": RefreshCwSvg,
  "svg/RotateCw.svg": RotateCwSvg,
  "svg/Rows3.svg": Rows3Svg,
  "svg/Search.svg": SearchSvg,
  "svg/SearchX.svg": SearchXSvg,
  "svg/Settings.svg": SettingsSvg,
  "svg/Settings2.svg": Settings2Svg,
  "svg/Square.svg": SquareSvg,
  "svg/SquarePen.svg": SquarePenSvg,
  "svg/SquareTerminal.svg": SquareTerminalSvg,
  "svg/Tag.svg": TagSvg,
  "svg/Ticket.svg": TicketSvg,
  "svg/Trash.svg": TrashSvg,
  "svg/TriangleAlert.svg": TriangleAlertSvg,
  "svg/Whiteboard.svg": WhiteboardSvg,
  "svg/Workflow.svg": WorkflowSvg,
  "svg/X.svg": XSvg,
};

let extendedDrawings: Record<string, string> | null = null;
let loadingExtended: Promise<void> | null = null;
const listeners = new Set<() => void>();

/** Registers the full extended glyph set synchronously (used by test setup and loader). */
export function registerExtendedGlyphs(drawings: Record<string, string>): void {
  extendedDrawings = drawings;
  for (const listener of listeners) listener();
}

/** Loads the extended desktop icon drawings chunk on demand or during idle time. */
export function loadExtendedGlyphs(): Promise<void> {
  if (extendedDrawings !== null) return Promise.resolve();
  if (!loadingExtended) {
    loadingExtended = import("./desktop-glyph-extended")
      .then((module) => {
        registerExtendedGlyphs(module.extendedDrawings);
      })
      .catch(() => {
        loadingExtended = null;
      });
  }
  return loadingExtended;
}

function subscribeGlyphs(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export type DesktopIconName = keyof typeof names;

/** Non-identity icon aliases; every other icon resolves to `svg/${name}.svg`. */
const ICON_ALIASES: Partial<Record<DesktopIconName, string>> = {
  AlertCircle: "svg/CircleAlert.svg",
  BookBookmark: "svg/BookMarked.svg",
  CheckCircle2: "svg/CircleCheck.svg",
  CheckSquare: "svg/SquareCheck.svg",
  CircleHelp: "svg/CircleQuestionMark.svg",
  Clock3: "svg/Clock.svg",
  Code2: "svg/CodeXml.svg",
  CodeSquare: "svg/SquareCode.svg",
  Cog: "svg/Settings.svg",
  Columns3Cog: "svg/ColumnsSettings.svg",
  Cuboid: "svg/Box.svg",
  FilePlus2: "svg/FilePlusCorner.svg",
  Filter: "svg/Funnel.svg",
  Grid2X2: "svg/Grid2x2.svg",
  HelpCircle: "svg/CircleQuestionMark.svg",
  Kanban: "svg/SquareKanban.svg",
  Laptop2: "svg/LaptopMinimal.svg",
  Layers2: "svg/Layers.svg",
  LayoutGrid: "svg/Grid2x2.svg",
  MoreHorizontal: "svg/Ellipsis.svg",
  MoveUpRight: "svg/ArrowUpRight.svg",
  PanelsLeftRight: "svg/Columns3.svg",
  PenLine: "svg/PencilLine.svg",
  PlayCircle: "svg/CirclePlay.svg",
  PlusSquare: "svg/SquarePlus.svg",
  RotateCcwClock: "svg/History.svg",
  Scan: "svg/Maximize.svg",
  ShieldQuestionMark: "svg/ShieldQuestion.svg",
  SlidersHorizontal: "svg/Settings2.svg",
  SquareDashedMousePointer: "svg/MousePointerSquareDashed.svg",
  Text: "svg/AlignLeft.svg",
  TextAlignStart: "svg/AlignLeft.svg",
  Trash2: "svg/Trash.svg",
  TriangleExclamationPoint: "svg/TriangleAlert.svg",
  Unlock: "svg/LockOpen.svg",
  XCircle: "svg/CircleX.svg",
};

/** Raw checked-in SVG markup for a desktop icon drawing. */
export function desktopIconSvg(name: DesktopIconName): string | undefined {
  const path = ICON_ALIASES[name] ?? `svg/${name}.svg`;
  return coreDrawings[path] ?? extendedDrawings?.[path];
}

/** Subscribes a component to a desktop icon's SVG markup, loading extended glyphs on miss. */
export function useDesktopIconSvg(name: DesktopIconName): string | undefined {
  const svg = useSyncExternalStore(
    subscribeGlyphs,
    () => desktopIconSvg(name),
    () => desktopIconSvg(name),
  );
  useEffect(() => {
    if (svg === undefined) void loadExtendedGlyphs();
  }, [svg]);
  return svg;
}
