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
  clearPersistedOwnerTabs,
  countPersistedBrowserTabs,
  createOwnerTabsRegistry,
  parseTabTarget,
  retitled,
  tabKey,
  type BrowserOwnerTab,
  type MainObjectOwner,
  type MainObjectPanelSnapshot,
  type MainObjectRecordKind,
  type OwnerTab,
  type OwnerTabs,
  type OwnerTabsRegistry,
  type OwnerTabsSnapshot,
  type RestoredTerminalSyncEntry,
  type SavedTerminal,
  type TabTarget,
  type TerminalOwnerTab,
} from "./owner-tabs";
export {
  createBrowserTarget,
  createTerminalTarget,
  formatBrowserTabTitle,
} from "./tab-targets";

export { MainObjectTabsProvider } from "./MainObjectTabsProvider";
export {
  openBrowserTab,
  terminalShortcuts,
  useOwnerTabsRuntime,
  useRunningTerminalOwners,
  type OwnerTabsRuntimeOptions,
} from "./owner-tabs-runtime";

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
export {
  DocumentTabStage,
  type DocumentTabStageProps,
} from "./DocumentTabStage";
export {
  ActiveMainObjectDocumentContext,
  MainObjectDocumentNavigationProvider,
  MainObjectDocumentOpenerContext,
  activeDocumentIdFromMainObjectTabs,
  createMainObjectDocumentOpener,
  openDocumentInMainObjectTab,
  useActiveMainObjectDocumentId,
  useActiveTabDocumentId,
  useMainObjectDocumentOpener,
  type MainObjectDocumentOpenOptions,
  type MainObjectDocumentOpener,
} from "./document-tab-opener";
export { TabsPanel, type TabsPanelItem } from "./TabsPanel";
export { useContainerWidth } from "./use-container-width";
