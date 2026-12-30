import { lazyView } from "@/app/lazy-view";

export const LazyPublishDialog = lazyView(() =>
  import("./PublishToSource").then((module) => module.PublishDialog),
);
