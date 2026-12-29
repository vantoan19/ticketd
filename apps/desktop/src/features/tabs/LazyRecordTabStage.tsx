import { lazyView } from "@/app/lazy-view";

export const LazyRecordTabStage = lazyView(() =>
  import("./RecordTabStage").then((module) => module.RecordTabStage),
);
