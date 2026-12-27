import { describe, expect, it } from "vitest";
import { agentRouteKey, agentRouteOf, type AgentRoute } from "./route";

describe("the place inside Agents", () => {
  it.each<AgentRoute>([
    { page: "directory" },
    { page: "new" },
    { page: "requests" },
    { page: "requests", agentId: "a1" },
    { page: "requests", requestId: "r1" },
    { page: "requests", agentId: "a1", requestId: "r1" },
    { page: "home", agentId: "a1" },
    { page: "overview", agentId: "a1" },
    { page: "profile", agentId: "a1", tab: "memory" },
  ])("comes back from its history key: %o", (route) => {
    expect(agentRouteOf(agentRouteKey(route))).toEqual(route);
  });

  it("falls back to the directory and to the first tab", () => {
    expect(agentRouteOf(null)).toEqual({ page: "directory" });
    expect(agentRouteOf("home/")).toEqual({ page: "directory" });
    expect(agentRouteOf("profile/a1/gone")).toEqual({
      page: "profile",
      agentId: "a1",
      tab: "profile",
    });
  });
});
