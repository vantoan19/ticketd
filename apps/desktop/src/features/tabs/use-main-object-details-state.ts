import { useCallback, useState } from "react";
import { isDetailsDockedPopover } from "./tabs-storage";

/**
 * Shared state machine for main-object Details column vs docked popover under
 * the 480px remaining-main-width rule (`canvas - panelWidth - 260 >= 480`).
 *
 * Crossing the 480px threshold live (window resize or Tabs divider drag)
 * transitions an open Details column into a docked popover and back.
 */
export function useMainObjectDetailsState({
  canvasWidth,
  tabsPanelOpen,
  panelWidth,
  defaultOpen = true,
  enabled = true,
}: {
  canvasWidth: number;
  tabsPanelOpen: boolean;
  panelWidth: number;
  defaultOpen?: boolean | undefined;
  enabled?: boolean | undefined;
}) {
  const detailsDocked = isDetailsDockedPopover(
    canvasWidth,
    tabsPanelOpen,
    panelWidth,
  );
  const [columnPreference, setColumnPreference] = useState<boolean>();
  const [dockedPreference, setDockedPreference] = useState<boolean>();

  const [prevDocked, setPrevDocked] = useState(detailsDocked);
  const [prevTabsOpen, setPrevTabsOpen] = useState(tabsPanelOpen);
  const tabsJustOpened = !prevTabsOpen && tabsPanelOpen;

  if (prevDocked !== detailsDocked || prevTabsOpen !== tabsPanelOpen) {
    setPrevDocked(detailsDocked);
    setPrevTabsOpen(tabsPanelOpen);
    if (!detailsDocked) {
      setDockedPreference(undefined);
    } else if (tabsJustOpened) {
      // Opening Tabs on a narrow canvas must not ambush with an open popover dialog.
      setDockedPreference(false);
    }
  }

  const detailsOpen =
    enabled &&
    Boolean(
      detailsDocked
        ? (dockedPreference ?? columnPreference ?? false)
        : (columnPreference ?? defaultOpen),
    );

  const toggleDetails = useCallback(() => {
    if (detailsDocked) {
      setDockedPreference(!detailsOpen);
    } else {
      setColumnPreference(!detailsOpen);
    }
  }, [detailsDocked, detailsOpen]);

  const closeDetails = useCallback(() => {
    if (detailsDocked) setDockedPreference(false);
    else setColumnPreference(false);
  }, [detailsDocked]);

  return {
    detailsDocked,
    detailsOpen,
    toggleDetails,
    closeDetails,
    setColumnPreference,
    setDockedPreference,
  };
}
