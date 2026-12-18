export {
  DEFAULT_TABS_PANEL_WIDTH,
  DETAILS_COLUMN_WIDTH,
  MIN_MAIN_WIDTH,
  MIN_TABS_PANEL_WIDTH,
  TABS_OBJECT_STORAGE_PREFIX,
  TABS_PANEL_OPEN_STORAGE_KEY,
  TABS_PANEL_WIDTH_STORAGE_KEY,
  clampTabsPanelWidth,
  isDetailsDockedPopover,
  mainObjectKey,
  mainObjectTabsStorageKey,
  maxTabsPanelWidth,
  readMainObjectTabs,
  readTabsPanelOpen,
  readTabsPanelWidth,
  remainingMainWidth,
  writeMainObjectTabs,
  writeTabsPanelOpen,
  writeTabsPanelWidth,
  type MainObjectKind,
  type PersistedMainObjectTabs,
  type PersistedTabEntry,
} from "./tabs-storage";

export {
  createMainObjectTabsRegistry,
  mainObjectTabKey,
  parseMainObjectTabTarget,
  type MainObjectOwner,
  type MainObjectPanelSnapshot,
  type MainObjectRecordKind,
  type MainObjectTab,
  type MainObjectTabSnapshot,
  type MainObjectTabStore,
  type MainObjectTabTarget,
  type MainObjectTabsRegistry,
} from "./main-object-tabs";

export { MainObjectTabsProvider } from "./MainObjectTabsProvider";

export {
  MainObjectAttachmentOpenerContext,
  useMainObjectAttachmentOpener,
  useMainObjectPanelState,
  useMainObjectTabStore,
  useMainObjectTabs,
  useOptionalMainObjectTabs,
  type MainObjectAttachmentOpener,
  type MainObjectNewTabControlRenderer,
  type MainObjectNewTabSlotProps,
  type MainObjectRecordTabContext,
  type MainObjectTabContextMenuRenderer,
  type MainObjectTabIconResolver,
  type MainObjectTabStageProps,
  type MainObjectTabStageRenderer,
  type MainObjectTabsContextValue,
  type MainObjectTabsExtensions,
} from "./main-object-tabs-context";

export { RecordTabStage, type RecordTabStageProps } from "./RecordTabStage";
export {
  createRecordTabExtension,
  type RecordTabExtensionOptions,
} from "./record-tab-extension";

export {
  MainObjectOwnerKeyContext,
  clearMainObjectViewMemory,
  isPromoteClick,
  readDetailsPreference,
  readDetailsSectionOpen,
  useMainObjectOwnerKey,
  writeDetailsPreference,
  writeDetailsSectionOpen,
  type RecordClickOptions,
  type RecordTabTarget,
} from "./record-tab-navigation";

export {
  MainObjectDetailsPopover,
  MainObjectDetailsSection,
  MainObjectHeaderControls,
} from "./MainObjectWorkspace";

export { useMainObjectDetailsState } from "./use-main-object-details-state";

export { MainObjectTabsPanel } from "./MainObjectTabsPanel";
export { TabsPanel, type TabsPanelItem } from "./TabsPanel";
export { useContainerWidth } from "./use-container-width";
