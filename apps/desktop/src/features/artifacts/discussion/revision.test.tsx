// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { agentRequests } from "@/lib/api/agent-requests";
import type { ArtifactView } from "@/lib/api/artifacts";
import { RevisionDialog } from "./RevisionDialog";

vi.mock("@/lib/api/agent-requests", () => ({
  agentRequests: { send: vi.fn() },
}));

const view = {
  id: "a1",
  title: "Checkout flow",
  version_id: "v3",
  number: 3,
  next_number: 4,
} as ArtifactView;

beforeEach(() => vi.mocked(agentRequests.send).mockReset());
afterEach(cleanup);

const show = () => {
  const onClose = vi.fn();
  render(
    <RevisionDialog
      view={view}
      discussionId="d1"
      agent={{ id: "designer", name: "Designer" }}
      suggestion="Replace Pay again with Check status."
      write={async (_key, _action, run) => {
        await run("request-1");
        return true;
      }}
      onClose={onClose}
    />,
  );
  return onClose;
};

describe("Request revision", () => {
  test("names the Agent and the starting version, and asks once", async () => {
    const user = userEvent.setup();
    const onClose = show();
    expect(screen.getByRole("dialog")).toHaveProperty(
      "textContent",
      expect.stringContaining("Checkout flow · v3"),
    );
    expect(agentRequests.send).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Create v4" }));

    await vi.waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(agentRequests.send).toHaveBeenCalledExactlyOnceWith(
      { discussionId: "d1", documentId: null, selection: null },
      expect.objectContaining({
        requestId: "request-1",
        agentId: "designer",
        change: { kind: "artifact", id: "a1", version_id: "v3" },
      }),
    );
  });

  test("Cancel asks for nothing", async () => {
    const user = userEvent.setup();
    const onClose = show();
    await user.click(screen.getByRole("button", { name: "Cancel" }));

    expect(onClose).toHaveBeenCalled();
    expect(agentRequests.send).not.toHaveBeenCalled();
  });
});
