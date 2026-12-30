import { lazyView } from "@/app/lazy-view";

export const LazyProjectFormDialog = lazyView(() =>
  import("./ProjectFormDialog").then((module) => module.ProjectFormDialog),
);
