import { lazyView } from "@/app/lazy-view";

export const LazyBrowserTabView = lazyView(() =>
  import("./BrowserTabView").then((module) => module.BrowserTabView),
);
