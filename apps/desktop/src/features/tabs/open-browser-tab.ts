import type { OwnerTabs } from "./owner-tabs";
import { createBrowserTarget } from "./tab-targets";

/**
 * Opens a Browser tab in `store`. Clicked web links open in the owner's italic
 * preview slot by default; explicit `+ → Browser` and pop-up tabs pass
 * `{ keep: true }`.
 */
export function openBrowserTab(
  store: OwnerTabs,
  url?: string,
  options?: { keep?: boolean },
): string {
  return store.open(
    createBrowserTarget({ url }),
    options?.keep ? { keep: true } : undefined,
  );
}
