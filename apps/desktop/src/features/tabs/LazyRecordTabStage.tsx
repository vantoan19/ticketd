import { lazy } from "react";

export const LazyRecordTabStage = lazy(() =>
  import("./RecordTabStage").then((module) => ({
    default: module.RecordTabStage,
  })),
);
