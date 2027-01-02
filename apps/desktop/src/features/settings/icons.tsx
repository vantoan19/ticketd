/*
 * Settings draws the desktop icon set, under the names the rest of the app
 * knows the same glyphs by. DesktopIcon sizes its artwork inline, so a place
 * that needs another size than 16 passes it here, not in CSS.
 */
import type { ComponentProps, ComponentType } from "react";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";

type GlyphProps = Pick<
  ComponentProps<typeof DesktopIcon>,
  "size" | "className" | "data-icon"
> & { "aria-hidden"?: boolean | "true" };

export type SettingsIcon = ComponentType<GlyphProps>;

function glyph(name: DesktopIconName): SettingsIcon {
  return function Glyph(props) {
    // DesktopIcon hides an unlabelled drawing itself.
    const rest = { ...props };
    delete rest["aria-hidden"];
    return <DesktopIcon name={name} {...rest} />;
  };
}

export const AlignLeft = glyph("AlignLeft");
export const Archive = glyph("Archive");
export const ArrowDown = glyph("ArrowDown");
export const ArrowLeft = glyph("ArrowLeft");
export const ArrowUp = glyph("ArrowUp");
export const ArrowUpRight = glyph("ArrowUpRight");
export const Ban = glyph("Ban");
export const Bell = glyph("Bell");
export const BookOpenText = glyph("BookOpenText");
export const Bot = glyph("Bot");
export const Calendar = glyph("Calendar");
export const Check = glyph("Check");
export const ChevronDown = glyph("ChevronDown");
export const ChevronLeft = glyph("ChevronLeft");
export const ChevronRight = glyph("ChevronRight");
export const CircleCheck = glyph("CircleCheck");
export const CircleDot = glyph("CircleDot");
export const Cloud = glyph("Cloud");
export const Coffee = glyph("Coffee");
export const Contrast = glyph("Contrast");
export const Copy = glyph("Copy");
export const Download = glyph("Download");
export const Ellipsis = glyph("Ellipsis");
export const ExternalLink = glyph("ExternalLink");
export const EyeOff = glyph("EyeOff");
export const FileCheck = glyph("FileCheck");
export const FileText = glyph("FileText");
export const FolderOpen = glyph("FolderOpen");
export const GitBranch = glyph("GitBranch");
export const Globe = glyph("Globe");
export const GripVertical = glyph("GripVertical");
export const HardDrive = glyph("HardDrive");
export const Info = glyph("Info");
export const Keyboard = glyph("Keyboard");
export const Layers = glyph("Layers");
export const LayoutGrid = glyph("LayoutGrid");
export const Link = glyph("Link");
export const ListChecks = glyph("ListChecks");
export const LogIn = glyph("LogIn");
export const Menu = glyph("Menu");
export const Monitor = glyph("Monitor");
export const Package = glyph("Package");
export const Palette = glyph("Palette");
export const Pencil = glyph("Pencil");
export const Plug = glyph("Plug");
export const Plus = glyph("Plus");
export const Puzzle = glyph("Puzzle");
export const RefreshCw = glyph("RefreshCw");
export const RotateCw = glyph("RotateCw");
export const ScrollText = glyph("ScrollText");
export const Search = glyph("Search");
export const SearchX = glyph("SearchX");
export const Shapes = glyph("Shapes");
export const SlidersHorizontal = glyph("SlidersHorizontal");
export const Star = glyph("Star");
export const Tag = glyph("Tag");
export const Terminal = glyph("Terminal");
export const Trash2 = glyph("Trash2");
export const Unlink = glyph("Unlink");
export const Upload = glyph("Upload");
export const UserRound = glyph("UserRound");
export const Workflow = glyph("Workflow");
export const X = glyph("X");
export const Zap = glyph("Zap");
