import type { MenuParts } from "@/components/ui/menu-parts";

type ContextMenuModule = typeof import("@/components/ui/context-menu");

export type ContextMenuRuntime = {
  ContextMenu: ContextMenuModule["ContextMenu"];
  ContextMenuTrigger: ContextMenuModule["ContextMenuTrigger"];
  ContextMenuContent: ContextMenuModule["ContextMenuContent"];
  contextParts: MenuParts;
  placeBesideRow: typeof import("@/components/ui/context-menu-anchor").placeBesideRow;
  MenuPartsProvider: typeof import("@/components/ui/menu-parts").MenuPartsProvider;
};

export function createContextParts(menu: ContextMenuModule): MenuParts {
  return {
    kind: "context",
    Item: menu.ContextMenuItem,
    CheckboxItem: menu.ContextMenuCheckboxItem,
    RadioGroup: menu.ContextMenuRadioGroup,
    RadioItem: menu.ContextMenuRadioItem,
    Label: menu.ContextMenuLabel,
    Separator: menu.ContextMenuSeparator,
    Shortcut: menu.ContextMenuShortcut,
    Meta: menu.ContextMenuMeta,
    Sub: menu.ContextMenuSub,
    SubTrigger: menu.ContextMenuSubTrigger,
    SubContent: menu.ContextMenuSubContent,
  };
}

let resolvedRuntime: ContextMenuRuntime | null = null;
let loadingRuntime: Promise<ContextMenuRuntime> | null = null;

/** Registers the Radix context-menu runtime synchronously (used in test setup). */
export function setSyncContextMenuRuntime(runtime: ContextMenuRuntime) {
  resolvedRuntime = runtime;
}

export function getSyncContextMenuRuntime(): ContextMenuRuntime | null {
  return resolvedRuntime;
}

export function loadContextMenuRuntime(): Promise<ContextMenuRuntime> {
  if (resolvedRuntime) return Promise.resolve(resolvedRuntime);
  if (!loadingRuntime) {
    loadingRuntime = Promise.all([
      import("@/components/ui/context-menu"),
      import("@/components/ui/context-menu-anchor"),
      import("@/components/ui/menu-parts"),
    ])
      .then(([menu, anchor, parts]) => {
        resolvedRuntime = {
          ContextMenu: menu.ContextMenu,
          ContextMenuTrigger: menu.ContextMenuTrigger,
          ContextMenuContent: menu.ContextMenuContent,
          contextParts: createContextParts(menu),
          placeBesideRow: anchor.placeBesideRow,
          MenuPartsProvider: parts.MenuPartsProvider,
        };
        return resolvedRuntime;
      })
      .catch((error: unknown) => {
        loadingRuntime = null;
        throw error;
      });
  }
  return loadingRuntime;
}
