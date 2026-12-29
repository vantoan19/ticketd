import { forwardRef, useEffect, useSyncExternalStore } from "react";
import {
  Icon as LucideIconBase,
  type IconNode,
  type LucideIcon,
  type LucideIconData,
  type LucideProps,
} from "lucide-react";
import names from "@/assets/icons/icons.json";
import AlarmClockSvg from "@/assets/icons/svg/AlarmClock.svg?raw";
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
import CloudSvg from "@/assets/icons/svg/Cloud.svg?raw";
import Columns3Svg from "@/assets/icons/svg/Columns3.svg?raw";
import CopySvg from "@/assets/icons/svg/Copy.svg?raw";
import CornerDownRightSvg from "@/assets/icons/svg/CornerDownRight.svg?raw";
import FileTextSvg from "@/assets/icons/svg/FileText.svg?raw";
import FolderSvg from "@/assets/icons/svg/Folder.svg?raw";
import FolderDashedSvg from "@/assets/icons/svg/FolderDashed.svg?raw";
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
import MessagesSquareSvg from "@/assets/icons/svg/MessagesSquare.svg?raw";
import MinusSvg from "@/assets/icons/svg/Minus.svg?raw";
import NetworkSvg from "@/assets/icons/svg/Network.svg?raw";
import PanelLeftSvg from "@/assets/icons/svg/PanelLeft.svg?raw";
import PanelLeftCloseSvg from "@/assets/icons/svg/PanelLeftClose.svg?raw";
import PanelLeftOpenSvg from "@/assets/icons/svg/PanelLeftOpen.svg?raw";
import PanelRightSvg from "@/assets/icons/svg/PanelRight.svg?raw";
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
  "svg/Cloud.svg": CloudSvg,
  "svg/Columns3.svg": Columns3Svg,
  "svg/Copy.svg": CopySvg,
  "svg/CornerDownRight.svg": CornerDownRightSvg,
  "svg/FileText.svg": FileTextSvg,
  "svg/Folder.svg": FolderSvg,
  "svg/FolderDashed.svg": FolderDashedSvg,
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
  "svg/MessagesSquare.svg": MessagesSquareSvg,
  "svg/Minus.svg": MinusSvg,
  "svg/Network.svg": NetworkSvg,
  "svg/PanelLeft.svg": PanelLeftSvg,
  "svg/PanelLeftClose.svg": PanelLeftCloseSvg,
  "svg/PanelLeftOpen.svg": PanelLeftOpenSvg,
  "svg/PanelRight.svg": PanelRightSvg,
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

/** Raw checked-in SVG markup for a desktop icon drawing. */
export function desktopIconSvg(name: DesktopIconName): string | undefined {
  const path = names[name];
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

/** One drawing's elements, with attributes spelled as React takes them. */
function nodes(svg: string): IconNode {
  const body = svg.includes("<svg")
    ? svg.slice(svg.indexOf(">") + 1, svg.lastIndexOf("</svg>"))
    : svg;
  return [...body.matchAll(/<([a-z]+)([^>]*?)\/?>/g)].map((element, key) => [
    element[1] as IconNode[number][0],
    {
      key: String(key),
      ...Object.fromEntries(
        [...(element[2] ?? "").matchAll(/([a-z-]+)="([^"]*)"/g)].map(
          (attribute) => [
            (attribute[1] ?? "").replace(/-([a-z])/g, (dash) =>
              dash.charAt(1).toUpperCase(),
            ),
            attribute[2] ?? "",
          ],
        ),
      ),
    },
  ]);
}

const parsedIcons = new Map<DesktopIconName, LucideIconData>();

function iconNameToKebab(name: DesktopIconName): string {
  return (
    name
      .replace(/([a-z])([A-Z0-9])/g, "$1-$2")
      .toLowerCase()
      .match(/\d+[xX]\d+|[A-Z]?[a-z]+|[A-Z]|\d+/g) ?? []
  ).join("-");
}

function iconData(
  name: DesktopIconName,
  svg: string | undefined,
): LucideIconData {
  const cached = parsedIcons.get(name);
  if (cached) return cached;
  const data: LucideIconData = {
    name: iconNameToKebab(name),
    size: 24,
    node: svg ? nodes(svg) : [],
  };
  if (svg !== undefined) parsedIcons.set(name, data);
  return data;
}

/**
 * The desktop set's drawing under Lucide's own class and props, for a caller
 * that passes an icon component or styles by that class. Parses the SVG nodes
 * lazily on first render rather than at module evaluation time.
 */
export function desktopGlyph(name: DesktopIconName): LucideIcon {
  const Glyph = forwardRef<SVGSVGElement, Omit<LucideProps, "ref">>(
    function DesktopGlyph(props, ref) {
      const svg = useDesktopIconSvg(name);
      return <LucideIconBase {...props} ref={ref} icon={iconData(name, svg)} />;
    },
  );
  Glyph.displayName = name;
  return Glyph;
}
