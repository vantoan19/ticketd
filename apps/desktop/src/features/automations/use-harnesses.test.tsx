// @vitest-environment jsdom
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { ChatClientContext } from "@/features/chats/client";
import {
  createMockChatClient,
  harnessStatus,
} from "@/features/chats/mock-client";
import { harnessStanding, useHarnessStatus } from "./use-harnesses";

afterEach(cleanup);

function HarnessProbe() {
  const statusOf = useHarnessStatus();
  const claude = statusOf("claude-code");
  const codex = statusOf("codex");
  return (
    <div>
      <output aria-label="claude">{harnessStanding(claude).label}</output>
      <output aria-label="codex">{harnessStanding(codex).label}</output>
      <output aria-label="codex-reason">
        {statusOf.reason("codex") ?? ""}
      </output>
      {statusOf.failure && (
        <div role="alert">
          <span>
            {statusOf.kept ? "Couldn't check again" : "Couldn't check"}
          </span>
          <button type="button" onClick={() => void statusOf.retry()}>
            Retry
          </button>
        </div>
      )}
    </div>
  );
}

test("useHarnessStatus keeps each agent's last known state and reason when a re-check fails, and retries", async () => {
  const client = createMockChatClient({
    harnesses: [
      { id: "claude-code", name: "Claude Code", status: "ready" },
      {
        id: "codex",
        name: "Codex",
        status: "not_installed",
        message: "Install Codex to run this agent.",
      },
    ],
  });
  const first = render(
    <ChatClientContext value={client}>
      <HarnessProbe />
    </ChatClientContext>,
  );
  await waitFor(() =>
    expect(screen.getByLabelText("claude").textContent).toBe("Ready"),
  );
  expect(screen.getByLabelText("codex").textContent).toBe("Not installed");
  expect(screen.getByLabelText("codex-reason").textContent).toBe(
    "Install Codex to run this agent.",
  );
  expect(screen.queryByRole("alert")).toBeNull();
  first.unmount();

  client.harnesses = () => Promise.reject(new Error("probe failed"));
  render(
    <ChatClientContext value={client}>
      <HarnessProbe />
    </ChatClientContext>,
  );

  // Kept state shows immediately while re-checking, and stays after the re-check fails.
  expect(screen.getByLabelText("claude").textContent).toBe("Ready");
  expect(screen.getByLabelText("codex").textContent).toBe("Not installed");
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("Couldn't check again");
  expect(screen.getByLabelText("claude").textContent).toBe("Ready");
  expect(screen.getByLabelText("codex").textContent).toBe("Not installed");
  expect(screen.getByLabelText("codex-reason").textContent).toBe(
    "Install Codex to run this agent.",
  );

  client.harnesses = async () => [
    harnessStatus({ id: "claude-code", name: "Claude Code", status: "ready" }),
    harnessStatus({ id: "codex", name: "Codex", status: "ready" }),
  ];
  await act(async () => {
    screen.getByRole("button", { name: "Retry" }).click();
  });
  await waitFor(() =>
    expect(screen.getByLabelText("codex").textContent).toBe("Ready"),
  );
  expect(screen.queryByRole("alert")).toBeNull();
});

test("useHarnessStatus reports unknown when the initial check fails with no prior state", async () => {
  const client = createMockChatClient();
  client.harnesses = () => Promise.reject(new Error("probe failed"));
  render(
    <ChatClientContext value={client}>
      <HarnessProbe />
    </ChatClientContext>,
  );
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("Couldn't check");
  expect(alert.textContent).not.toContain("Couldn't check again");
  expect(screen.getByLabelText("claude").textContent).toBe("Could not check");
  expect(screen.getByLabelText("codex").textContent).toBe("Could not check");
});
