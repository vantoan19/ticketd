// @vitest-environment jsdom
import { renderHook, waitFor } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { agentsClient } from "@/features/agents/client";
import { useAgentFilter } from "@/features/agents/use-agent-filter";

test("a handoff reads again who answers in each Chat", async () => {
  const read = vi.spyOn(agentsClient, "chats").mockResolvedValue([]);
  const view = renderHook(({ chats }) => useAgentFilter(chats), {
    initialProps: { chats: [{ id: "c1", started_agent_name: "Builder" }] },
  });
  await waitFor(() => expect(read).toHaveBeenCalledTimes(1));
  view.rerender({ chats: [{ id: "c1", started_agent_name: "Builder" }] });
  expect(read).toHaveBeenCalledTimes(1);
  view.rerender({ chats: [{ id: "c1", started_agent_name: "Reviewer" }] });
  await waitFor(() => expect(read).toHaveBeenCalledTimes(2));
});
