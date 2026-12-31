import { lazyView } from "@/app/lazy-view";

export const LazyAgentBrowserPane = lazyView(() =>
  import("./AgentBrowserPane").then((module) => module.AgentBrowserPane),
);
