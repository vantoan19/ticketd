export {
  BrowserTabView,
  type BrowserTabMetadataChange,
  type BrowserTabViewProps,
} from "./BrowserTabView";
export {
  BrowserNoticeBar,
  type BrowserNoticeBarProps,
} from "./BrowserNoticeBar";
export {
  extractNoticeHost,
  formatAddressParts,
  isDevicePermissionKind,
  permissionEventToNotice,
  type BrowserDevicePermission,
  type BrowserNotice,
} from "./browser-helpers";
export {
  OVERLAY_SELECTOR,
  createBrowserOverlayCoordinator,
  findOverlappingOverlays,
  rectsOverlap,
  type BrowserOverlayCoordinator,
  type BrowserOverlayCoordinatorOptions,
  type BrowserOverlayPlaceholder,
  type OverlapRect,
} from "./overlay-coordinator";
