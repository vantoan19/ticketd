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
  "aria-label"?: string;
  "aria-description"?: string;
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
      keepOpen?: boolean;
      disabled?: boolean;
    }
  >;
  RadioGroup: React.ComponentType<
    Children & { value: string; onValueChange?: (value: string) => void }
  >;
  RadioItem: React.ComponentType<
    Children & {
      value: string;
      disabled?: boolean;
      onSelect?: (event: Event) => void;
    }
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
  SubContent: DropdownMenuSubContent,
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

/**
 * Decides where hairlines sit between menu groups (`separators[i]` is true
 * when a hairline goes before group `i`). Hairlines divide non-empty groups
 * while ensuring a single-row group only sits at the top or bottom: any
 * 1-row middle group pairs with an adjacent middle singleton or merges into
 * the preceding group.
 */
export function menuGroupSeparators(counts: readonly number[]): boolean[] {
  const separators = counts.map(() => false);
  const runs = counts
    .map((count, index) => ({ count, start: index }))
    .filter((group) => group.count > 0);
  if (runs.length <= 1) return separators;
  let i = 1;
  while (i < runs.length - 1) {
    if (runs[i]!.count === 1) {
      if (i + 1 < runs.length - 1 && runs[i + 1]!.count === 1) {
        runs[i]!.count += runs[i + 1]!.count;
        runs.splice(i + 1, 1);
        i += 1;
      } else {
        runs[i - 1]!.count += runs[i]!.count;
        runs.splice(i, 1);
      }
    } else {
      i += 1;
    }
  }
  for (let r = 1; r < runs.length; r++) separators[runs[r]!.start] = true;
  return separators;
}
