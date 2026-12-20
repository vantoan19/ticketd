import { createContext, useContext } from "react";

/**
 * Click options passed when following a Ticket or Plan reference from any main
 * object (Chat, Ticket, or Plan).
 */
export type RecordClickOptions = {
  /** Promote straight to the main object (⌘-click / Ctrl-click), bypassing tabs. */
  promote?: boolean | undefined;
  /** Open as a kept tab instead of the shared italic preview tab. */
  keep?: boolean | undefined;
  /** Optional display title hint (e.g. a Plan's name before it finishes loading). */
  title?: string | undefined;
};

/**
 * Returns true when a click carried the platform promote modifier (⌘-click on
 * macOS or Ctrl-click on Windows/Linux).
 */
export function isPromoteClick(
  event?: { metaKey?: boolean; ctrlKey?: boolean } | null,
): boolean {
  return Boolean(event && (event.metaKey || event.ctrlKey));
}

/** A Ticket or Plan target that can be opened in a tab or promoted to main. */
export type RecordTabTarget =
  | {
      recordKind: "ticket";
      reference: string;
      title?: string | undefined;
    }
  | {
      recordKind: "plan";
      id: string;
      title?: string | undefined;
    };

/**
 * Provides the active main object's key (`chat:<id>`, `ticket:<ref>`,
 * `plan:<id>`) so collapsible Details sections remember their open/collapsed
 * state across `Open ↗` and `Back` / `Forward` during the window session.
 */
export const MainObjectOwnerKeyContext = createContext<string | null>(null);

export function useMainObjectOwnerKey(): string | null {
  return useContext(MainObjectOwnerKeyContext);
}

/**
 * Session-only, in-memory view state per main object (never saved to storage
 * or synced — ADR 0011 / ADR 0039). Preserves collapsed Details sections and
 * Details open/closed preference across `Open ↗` and `Back` / `Forward`.
 */
const sectionStateByOwner = new Map<string, Map<string, boolean>>();
const detailsOpenByOwner = new Map<string, boolean>();

export function readDetailsSectionOpen(
  ownerKey: string | null | undefined,
  sectionKey: string,
): boolean | undefined {
  if (!ownerKey) return undefined;
  return sectionStateByOwner.get(ownerKey)?.get(sectionKey);
}

export function writeDetailsSectionOpen(
  ownerKey: string | null | undefined,
  sectionKey: string,
  open: boolean,
): void {
  if (!ownerKey) return;
  let map = sectionStateByOwner.get(ownerKey);
  if (!map) {
    map = new Map<string, boolean>();
    sectionStateByOwner.set(ownerKey, map);
  }
  map.set(sectionKey, open);
}

export function readDetailsPreference(
  ownerKey: string | null | undefined,
): boolean | undefined {
  if (!ownerKey) return undefined;
  return detailsOpenByOwner.get(ownerKey);
}

export function writeDetailsPreference(
  ownerKey: string | null | undefined,
  open: boolean,
): void {
  if (!ownerKey) return;
  detailsOpenByOwner.set(ownerKey, open);
}

/** Drops session-only Details memory (used on Workspace replace and tests). */
export function clearMainObjectViewMemory(): void {
  sectionStateByOwner.clear();
  detailsOpenByOwner.clear();
}
