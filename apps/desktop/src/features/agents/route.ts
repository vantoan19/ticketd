/** Where you are inside Agents. The shell's history keeps it as one string key. */
export const PROFILE_TABS = [
  "profile",
  "access",
  "memory",
  "suggestions",
  "activity",
] as const;
export type ProfileTab = (typeof PROFILE_TABS)[number];

export type AgentRoute =
  | { page: "directory" }
  | { page: "new"; planning?: boolean }
  /** Every change an Agent suggested that waits for the person. */
  | { page: "suggestions" }
  /** Requests from every Agent, or from one, with one of them open. */
  | { page: "requests"; agentId?: string; requestId?: string }
  /** The Agent's own Chat. */
  | { page: "home"; agentId: string }
  | { page: "overview"; agentId: string }
  | { page: "profile"; agentId: string; tab: ProfileTab };

/** Opens a place inside Agents from anywhere in the app. */
export type OpenAgents = (route: AgentRoute) => void;

export function agentRouteKey(route: AgentRoute): string {
  switch (route.page) {
    case "directory":
    case "suggestions":
      return route.page;
    case "new":
      return route.planning ? "new/today" : "new";
    case "requests":
      return ["requests", route.agentId ?? "", route.requestId ?? ""].join("/");
    case "profile":
      return ["profile", route.agentId, route.tab].join("/");
    default:
      return [route.page, route.agentId].join("/");
  }
}

export function agentRouteOf(key: string | null): AgentRoute {
  const [page, first, second] = (key ?? "").split("/");
  if (page === "new")
    return { page, ...(first === "today" && { planning: true }) };
  if (page === "suggestions") return { page };
  if (page === "requests")
    return {
      page,
      ...(first && { agentId: first }),
      ...(second && { requestId: second }),
    };
  if (first && (page === "home" || page === "overview"))
    return { page, agentId: first };
  if (first && page === "profile")
    return {
      page,
      agentId: first,
      tab: PROFILE_TABS.find((tab) => tab === second) ?? "profile",
    };
  return { page: "directory" };
}
