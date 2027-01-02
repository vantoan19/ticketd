import { createElement, forwardRef } from "react";
import {
  Icon as LucideIconBase,
  type IconNode,
  type LucideIcon,
  type LucideIconData,
  type LucideProps,
} from "lucide-react";
import { useDesktopIconSvg, type DesktopIconName } from "@/lib/desktop-glyph";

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

function desktopGlyph(name: DesktopIconName): LucideIcon {
  const Glyph = forwardRef<SVGSVGElement, Omit<LucideProps, "ref">>(
    function DesktopGlyph(props, ref) {
      const svg = useDesktopIconSvg(name);
      return createElement(LucideIconBase, {
        ...props,
        ref,
        icon: iconData(name, svg),
      });
    },
  );
  Glyph.displayName = name;
  return Glyph;
}

/** The desktop drawings as components, for a caller that passes an icon or sets its props. */
export const Activity = desktopGlyph("Activity");
export const AlertCircle = desktopGlyph("AlertCircle");
export const AppWindow = desktopGlyph("AppWindow");
export const Archive = desktopGlyph("Archive");
export const ArrowDown = desktopGlyph("ArrowDown");
export const ArrowDownToLine = desktopGlyph("ArrowDownToLine");
export const ArrowLeft = desktopGlyph("ArrowLeft");
export const ArrowRight = desktopGlyph("ArrowRight");
export const ArrowRightToLine = desktopGlyph("ArrowRightToLine");
export const ArrowUp = desktopGlyph("ArrowUp");
export const ArrowUpRight = desktopGlyph("ArrowUpRight");
export const AtSign = desktopGlyph("AtSign");
export const Bell = desktopGlyph("Bell");
export const BellOff = desktopGlyph("BellOff");
export const BookOpenText = desktopGlyph("BookOpenText");
export const Box = desktopGlyph("Box");
export const Bot = desktopGlyph("Bot");
export const Braces = desktopGlyph("Braces");
export const Brain = desktopGlyph("Brain");
export const CalendarClock = desktopGlyph("CalendarClock");
export const CameraOff = desktopGlyph("CameraOff");
export const ChartNoAxesColumn = desktopGlyph("ChartNoAxesColumn");
export const Check = desktopGlyph("Check");
export const CheckCheck = desktopGlyph("CheckCheck");
export const CheckSquare = desktopGlyph("CheckSquare");
export const ChevronDown = desktopGlyph("ChevronDown");
export const ChevronLeft = desktopGlyph("ChevronLeft");
export const ChevronRight = desktopGlyph("ChevronRight");
export const ChevronUp = desktopGlyph("ChevronUp");
export const Circle = desktopGlyph("Circle");
export const CircleAlert = desktopGlyph("CircleAlert");
export const CircleCheck = desktopGlyph("CircleCheck");
export const CircleDashed = desktopGlyph("CircleDashed");
export const CircleDot = desktopGlyph("CircleDot");
export const CircleMinus = desktopGlyph("CircleMinus");
export const CirclePause = desktopGlyph("CirclePause");
export const CirclePlus = desktopGlyph("CirclePlus");
export const CircleStop = desktopGlyph("CircleStop");
export const CircleX = desktopGlyph("CircleX");
export const Clock = desktopGlyph("Clock");
export const Cloud = desktopGlyph("Cloud");
export const Columns2 = desktopGlyph("Columns2");
export const Columns3 = desktopGlyph("Columns3");
export const Copy = desktopGlyph("Copy");
export const CopyPlus = desktopGlyph("CopyPlus");
export const CornerDownRight = desktopGlyph("CornerDownRight");
export const CornerUpRight = desktopGlyph("CornerUpRight");
export const Crosshair = desktopGlyph("Crosshair");
export const Download = desktopGlyph("Download");
export const ExternalLink = desktopGlyph("ExternalLink");
export const Eye = desktopGlyph("Eye");
export const EyeOff = desktopGlyph("EyeOff");
export const File = desktopGlyph("File");
export const FileDiff = desktopGlyph("FileDiff");
export const FileExclamationPoint = desktopGlyph("FileExclamationPoint");
export const FilePlus2 = desktopGlyph("FilePlus2");
export const FileText = desktopGlyph("FileText");
export const FlaskConical = desktopGlyph("FlaskConical");
export const Folder = desktopGlyph("Folder");
export const FolderKanban = desktopGlyph("FolderKanban");
export const FolderOpen = desktopGlyph("FolderOpen");
export const FolderPlus = desktopGlyph("FolderPlus");
export const FolderX = desktopGlyph("FolderX");
export const GitBranch = desktopGlyph("GitBranch");
export const GitBranchPlus = desktopGlyph("GitBranchPlus");
export const GitCommitHorizontal = desktopGlyph("GitCommitHorizontal");
export const GitCompare = desktopGlyph("GitCompare");
export const GitPullRequest = desktopGlyph("GitPullRequest");
export const Globe = desktopGlyph("Globe");
export const HardDrive = desktopGlyph("HardDrive");
export const History = desktopGlyph("History");
export const Image = desktopGlyph("Image");
export const Inbox = desktopGlyph("Inbox");
export const Info = desktopGlyph("Info");
export const LaptopMinimal = desktopGlyph("LaptopMinimal");
export const Layers = desktopGlyph("Layers");
export const Lightbulb = desktopGlyph("Lightbulb");
export const Link2 = desktopGlyph("Link2");
export const List = desktopGlyph("List");
export const ListChecks = desktopGlyph("ListChecks");
export const ListPlus = desktopGlyph("ListPlus");
export const ListTodo = desktopGlyph("ListTodo");
export const ListX = desktopGlyph("ListX");
export const LoaderCircle = desktopGlyph("LoaderCircle");
export const Mail = desktopGlyph("Mail");
export const MailOpen = desktopGlyph("MailOpen");
export const MapPinOff = desktopGlyph("MapPinOff");
export const Maximize2 = desktopGlyph("Maximize2");
export const MessageCircle = desktopGlyph("MessageCircle");
export const MessageCircleQuestionMark = desktopGlyph(
  "MessageCircleQuestionMark",
);
export const MessageSquare = desktopGlyph("MessageSquare");
export const MessageSquarePlus = desktopGlyph("MessageSquarePlus");
export const MessageSquareText = desktopGlyph("MessageSquareText");
export const MessageSquareWarning = desktopGlyph("MessageSquareWarning");
export const MessagesSquare = desktopGlyph("MessagesSquare");
export const MicOff = desktopGlyph("MicOff");
export const Minimize2 = desktopGlyph("Minimize2");
export const MoreHorizontal = desktopGlyph("MoreHorizontal");
export const Network = desktopGlyph("Network");
export const Package = desktopGlyph("Package");
export const PanelLeft = desktopGlyph("PanelLeft");
export const PanelLeftClose = desktopGlyph("PanelLeftClose");
export const PanelLeftOpen = desktopGlyph("PanelLeftOpen");
export const PanelTopOpen = desktopGlyph("PanelTopOpen");
export const Paperclip = desktopGlyph("Paperclip");
export const Pencil = desktopGlyph("Pencil");
export const PenTool = desktopGlyph("PenTool");
export const Pin = desktopGlyph("Pin");
export const PinOff = desktopGlyph("PinOff");
export const Play = desktopGlyph("Play");
export const Plug = desktopGlyph("Plug");
export const Plus = desktopGlyph("Plus");
export const Power = desktopGlyph("Power");
export const Quote = desktopGlyph("Quote");
export const RefreshCw = desktopGlyph("RefreshCw");
export const Replace = desktopGlyph("Replace");
export const RotateCcw = desktopGlyph("RotateCcw");
export const RotateCw = desktopGlyph("RotateCw");
export const ScreenShareOff = desktopGlyph("ScreenShareOff");
export const ScrollText = desktopGlyph("ScrollText");
export const Search = desktopGlyph("Search");
export const SearchX = desktopGlyph("SearchX");
export const Server = desktopGlyph("Server");
export const Settings = desktopGlyph("Settings");
export const Settings2 = desktopGlyph("Settings2");
export const Shapes = desktopGlyph("Shapes");
export const Shield = desktopGlyph("Shield");
export const ShieldCheck = desktopGlyph("ShieldCheck");
export const ShieldOff = desktopGlyph("ShieldOff");
export const ShieldQuestion = desktopGlyph("ShieldQuestion");
export const SlidersHorizontal = desktopGlyph("SlidersHorizontal");
export const Split = desktopGlyph("Split");
export const Square = desktopGlyph("Square");
export const SquarePen = desktopGlyph("SquarePen");
export const SquarePlus = desktopGlyph("SquarePlus");
export const SquareTerminal = desktopGlyph("SquareTerminal");
export const Star = desktopGlyph("Star");
export const StarOff = desktopGlyph("StarOff");
export const Sun = desktopGlyph("Sun");
export const Sunrise = desktopGlyph("Sunrise");
export const Tag = desktopGlyph("Tag");
export const Tags = desktopGlyph("Tags");
export const Terminal = desktopGlyph("Terminal");
export const TextWrap = desktopGlyph("TextWrap");
export const Ticket = desktopGlyph("Ticket");
export const Trash2 = desktopGlyph("Trash2");
export const TriangleAlert = desktopGlyph("TriangleAlert");
export const Unlink = desktopGlyph("Unlink");
export const Unplug = desktopGlyph("Unplug");
export const Upload = desktopGlyph("Upload");
export const User = desktopGlyph("User");
export const UserMinus = desktopGlyph("UserMinus");
export const UserPlus = desktopGlyph("UserPlus");
export const UserRound = desktopGlyph("UserRound");
export const Workflow = desktopGlyph("Workflow");
export const Wrench = desktopGlyph("Wrench");
export const X = desktopGlyph("X");

// The desktop set has no drawing for this one.
export { ArchiveRestore } from "lucide-react";
