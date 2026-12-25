import {
  useState,
  type FocusEventHandler,
  type KeyboardEventHandler,
  type RefObject,
} from "react";
import { focusNavigatorRow } from "@/lib/navigator";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  type ShortcutId,
} from "@/lib/shortcuts";
import {
  loadPreferences,
  setPreference,
  usePreferences,
} from "@/lib/preferences";

export type GroupedListItemProps = {
  "data-grouped-list-item": "";
  "aria-keyshortcuts": string;
  tabIndex: 0 | -1;
  onFocus: FocusEventHandler<HTMLButtonElement>;
  onKeyDown: KeyboardEventHandler<HTMLButtonElement>;
};

/**
 * For `memo` on a row: whether nothing it is given changed. `roving` is a new object on
 * every draw, but its handlers depend only on the row, so its values decide.
 */
export function sameRowProps<P extends { roving: GroupedListItemProps }>(
  before: P,
  after: P,
) {
  return (Object.keys({ ...before, ...after }) as (keyof P)[]).every((key) =>
    key === "roving"
      ? before.roving.tabIndex === after.roving.tabIndex &&
        before.roving["aria-keyshortcuts"] === after.roving["aria-keyshortcuts"]
      : before[key] === after[key],
  );
}

/** Keep the folds for each list in the computer's interface preferences. */
export function useGroupFolds(list: "documentGroups" | "fileGroups") {
  const groups = usePreferences()[list];
  return {
    groups,
    isOpen: (id: string, defaultOpen = true) =>
      Object.hasOwn(groups, id) ? (groups[id] ?? defaultOpen) : defaultOpen,
    setOpen: (id: string, open: boolean) =>
      setPreference(list, { ...loadPreferences()[list], [id]: open }),
  };
}

/**
 * Headers and rows share one Tab stop. Pass the visible IDs in DOM order.
 */
export function useGroupedListFocus(
  root: RefObject<HTMLElement | null>,
  visibleIds: readonly string[],
  moveShortcut: ShortcutId,
  selectedId?: string,
) {
  const [focused, setFocused] = useState<string | null>(null);
  const tabId =
    visibleIds.find((id) => id === focused) ??
    visibleIds.find((id) => id === selectedId) ??
    visibleIds[0];
  const shortcuts = ariaKeyShortcuts(moveShortcut);
  return {
    focusedId: focused,
    // A repeated row still participates in arrow navigation, with its Tab stop
    // on the original (e.g. the Pinned copy of a row that also appears in a group).
    item(id: string, duplicate = false): GroupedListItemProps {
      return {
        "data-grouped-list-item": "",
        "aria-keyshortcuts": shortcuts,
        tabIndex: !duplicate && id === tabId ? 0 : -1,
        onFocus: () => setFocused(id),
        onKeyDown: (event) => {
          if (!matchesShortcut(event, moveShortcut)) return;
          event.preventDefault();
          event.stopPropagation();
          focusNavigatorRow(
            Array.from(
              root.current?.querySelectorAll<HTMLButtonElement>(
                "[data-grouped-list-item]",
              ) ?? [],
            ),
            event.currentTarget,
            event.key,
          );
        },
      };
    },
  };
}
