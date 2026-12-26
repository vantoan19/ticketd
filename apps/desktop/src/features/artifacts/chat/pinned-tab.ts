import type { OwnerTab } from "@/features/tabs/owner-tabs";

/** The same tab showing another version; null follows current. */
export const pinned =
  (version: string | null) =>
  (tab: OwnerTab): OwnerTab =>
    tab.kind === "record" ? { ...tab, version: version ?? undefined } : tab;
