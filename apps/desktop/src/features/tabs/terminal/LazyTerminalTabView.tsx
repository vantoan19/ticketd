import { lazy } from "react";

export const LazyTerminalTabView = lazy(() =>
  import("./TerminalTabView").then((module) => ({
    default: module.TerminalTabView,
  })),
);
