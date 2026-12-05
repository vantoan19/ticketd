import * as React from "react";
import {
  ContextMenuCheckboxItem,
  ContextMenuItem,
  ContextMenuLabel,
  ContextMenuMeta,
  ContextMenuRadioGroup,
  ContextMenuRadioItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
} from "@/components/ui/context-menu";
import {
  DropdownMenuCheckboxItem,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuMeta,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
} from "@/components/ui/dropdown-menu";

type Children = { children?: React.ReactNode; className?: string };

export type MenuItemProps = Children & {
  onSelect?: (event: Event) => void;
  disabled?: boolean;
  /** Why a disabled row is unavailable, on a 12/16 line under its label. */
  reason?: React.ReactNode;
  variant?: "default" | "destructive";
  textValue?: string;
};

/**
 * The row components of one menu kind. A record's actions are written once
 * against `useMenuParts()` and render the same rows, icons, keys and reasons
 * in its ⋯ DropdownMenu and its right-click ContextMenu.
 */
export type MenuParts = {
  kind: "dropdown" | "context";
  Item: React.ComponentType<MenuItemProps>;
  CheckboxItem: React.ComponentType<
    Children & {
      checked: boolean;
      onCheckedChange?: (checked: boolean) => void;
      onSelect?: (event: Event) => void;
      disabled?: boolean;
    }
  >;
  RadioGroup: React.ComponentType<
    Children & { value: string; onValueChange?: (value: string) => void }
  >;
  RadioItem: React.ComponentType<
    Children & { value: string; disabled?: boolean }
  >;
  Label: React.ComponentType<Children>;
  Separator: React.ComponentType<{ className?: string }>;
  /** A key that does the same thing on the focused record: mono. */
  Shortcut: React.ComponentType<Children>;
  /** A value such as a time or "2 of 3": sans. */
  Meta: React.ComponentType<Children>;
  Sub: React.ComponentType<{ children?: React.ReactNode }>;
  SubTrigger: React.ComponentType<Children & { disabled?: boolean }>;
  SubContent: React.ComponentType<Children & { indicators?: boolean }>;
};

/** Dropdown submenus take no `indicators` yet; the grid lands with T-UB617. */
function DropdownSubContent(props: Children & { indicators?: boolean }) {
  const { indicators, ...rest } = props;
  void indicators;
  return React.createElement(DropdownMenuSubContent, rest);
}

export const dropdownParts: MenuParts = {
  kind: "dropdown",
  Item: DropdownMenuItem,
  CheckboxItem: DropdownMenuCheckboxItem,
  RadioGroup: DropdownMenuRadioGroup,
  RadioItem: DropdownMenuRadioItem,
  Label: DropdownMenuLabel,
  Separator: DropdownMenuSeparator,
  Shortcut: DropdownMenuShortcut,
  Meta: DropdownMenuMeta,
  Sub: DropdownMenuSub,
  SubTrigger: DropdownMenuSubTrigger,
  SubContent: DropdownSubContent,
};

export const contextParts: MenuParts = {
  kind: "context",
  Item: ContextMenuItem,
  CheckboxItem: ContextMenuCheckboxItem,
  RadioGroup: ContextMenuRadioGroup,
  RadioItem: ContextMenuRadioItem,
  Label: ContextMenuLabel,
  Separator: ContextMenuSeparator,
  Shortcut: ContextMenuShortcut,
  Meta: ContextMenuMeta,
  Sub: ContextMenuSub,
  SubTrigger: ContextMenuSubTrigger,
  SubContent: ContextMenuSubContent,
};

const PartsContext = React.createContext<MenuParts>(dropdownParts);

/** `<MenuPartsProvider value={contextParts}>` renders its subtree with that kind's rows. */
export const MenuPartsProvider = PartsContext.Provider;

/** The row components of the menu this subtree renders inside. */
export function useMenuParts() {
  return React.use(PartsContext);
}
