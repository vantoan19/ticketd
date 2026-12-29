import { lazyView } from "@/app/lazy-view";

export const LazyMainObjectTabsPanel = lazyView(() =>
  import("@/features/tabs/MainObjectTabsPanel").then(
    (module) => module.MainObjectTabsPanel,
  ),
);
