import { useCallback, useState } from "react";
import {
  readDetailsPreference,
  writeDetailsPreference,
} from "./record-tab-navigation";
import { isDetailsDockedPopover } from "./tabs-storage";

/**
 * Shared state machine for main-object Details column vs docked popover under
 * the 480px remaining-main-width rule (`canvas - panelWidth - 260 >= 480`).
 *
 * Crossing into docked mode (`false -> true`, via resize or opening Tabs)
 * steps Details aside quietly instead of ambushing the user with an open
 * popover; widening back above 480px restores the remembered column preference.
 */
export function useMainObjectDetailsState({
  canvasWidth,
  tabsPanelOpen,
  panelWidth,
  defaultOpen = true,
  enabled = true,
  ownerKey = null,
}: {
  canvasWidth: number;
  tabsPanelOpen: boolean;
  panelWidth: number;
  defaultOpen?: boolean | undefined;
  enabled?: boolean | undefined;
  ownerKey?: string | null | undefined;
}) {
  const detailsDocked = isDetailsDockedPopover(
    canvasWidth,
    tabsPanelOpen,
    panelWidth,
  );
  const [columnState, setColumnState] = useState<{
    ownerKey: string | null;
    value: boolean | undefined;
  }>(() => ({
    ownerKey,
    value: readDetailsPreference(ownerKey),
  }));
  const [dockedPreference, setDockedPreference] = useState<boolean>();

  if (columnState.ownerKey !== ownerKey) {
    setColumnState({
      ownerKey,
      value: readDetailsPreference(ownerKey),
    });
    setDockedPreference(undefined);
  }
  const columnPreference = columnState.value;
  const setColumnPreference = useCallback(
    (next: boolean | undefined) => {
      if (next !== undefined) writeDetailsPreference(ownerKey, next);
      setColumnState({ ownerKey, value: next });
    },
    [ownerKey],
  );

  const [prevDocked, setPrevDocked] = useState(detailsDocked);
  const [prevTabsOpen, setPrevTabsOpen] = useState(tabsPanelOpen);
  const enteredDocked = !prevDocked && detailsDocked;
  const tabsJustOpened = !prevTabsOpen && tabsPanelOpen;

  if (prevDocked !== detailsDocked || prevTabsOpen !== tabsPanelOpen) {
    setPrevDocked(detailsDocked);
    setPrevTabsOpen(tabsPanelOpen);
    if (!detailsDocked) {
      setDockedPreference(undefined);
    } else if (enteredDocked || tabsJustOpened) {
      // Stepping into docked mode (resize or opening Tabs) steps Details aside
      // quietly instead of ambushing the user with an open popover dialog.
      setDockedPreference(false);
    }
  }

  const detailsOpen =
    enabled &&
    Boolean(
      detailsDocked
        ? (dockedPreference ?? false)
        : (columnPreference ?? defaultOpen),
    );

  const toggleDetails = useCallback(() => {
    if (detailsDocked) {
      setDockedPreference(!detailsOpen);
    } else {
      setColumnPreference(!detailsOpen);
    }
  }, [detailsDocked, detailsOpen, setColumnPreference]);

  const closeDetails = useCallback(() => {
    if (detailsDocked) setDockedPreference(false);
    else setColumnPreference(false);
  }, [detailsDocked, setColumnPreference]);

  return {
    detailsDocked,
    detailsOpen,
    toggleDetails,
    closeDetails,
    setColumnPreference,
    setDockedPreference,
  };
}
