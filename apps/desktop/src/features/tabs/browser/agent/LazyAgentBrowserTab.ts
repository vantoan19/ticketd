import { lazyView } from "@/app/lazy-view";

export const LazyAgentBrowserTab = lazyView(() =>
  import("./AgentBrowserTab").then((module) => module.AgentBrowserTab),
);
