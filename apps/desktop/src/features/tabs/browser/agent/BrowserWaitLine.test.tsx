// @vitest-environment jsdom
import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { BrowserWaitLines } from "./BrowserWaitLine";
import { browser, fakeClient } from "./fake-client";
import { AgentBrowserClientContext } from "./store";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it("counts down while its Chat's agent waits, can be cancelled, and goes", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const waiting = browser({
    stage: "queued",
    live: false,
    closes_at: Date.now() + 18_000,
  });
  const desktop = fakeClient([waiting, { ...waiting, id: "b2", chat: "c2" }]);
  render(
    <AgentBrowserClientContext value={desktop.client}>
      <div className="chat-scroll" tabIndex={-1}>
        <BrowserWaitLines chatId="c1" />
      </div>
    </AgentBrowserClientContext>,
  );

  const line = await screen.findByText(/gives up in 18 s/);
  const status = screen.getByRole("status");
  const spoken = "Waiting for a free browser · Two are in use";
  await act(() => vi.advanceTimersByTimeAsync(10));
  expect(status.textContent).toBe(spoken);
  // The seconds are for the eyes only.
  expect(line.getAttribute("aria-hidden")).toBe("true");

  await act(() => vi.advanceTimersByTimeAsync(3000));
  expect(line.textContent).toBe(`${spoken} · gives up in 15 s`);
  expect(status.textContent).toBe(spoken);

  const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
  await user.tab();
  await user.keyboard("{Enter}");
  await user.keyboard("{Enter}");
  expect(
    screen.getByRole("button", { name: "Cancelling…" }).dataset.busy,
  ).toBeDefined();
  expect(desktop.client.control).toHaveBeenCalledExactlyOnceWith("b1", "stop");

  act(() => desktop.change({ ...waiting, stage: "opening" }));
  expect(screen.queryByRole("button")).toBeNull();
  expect(screen.queryByRole("status")).toBeNull();
  // Its Cancel had the focus, which stays in the Chat.
  expect(document.activeElement?.className).toBe("chat-scroll");
});

it("leaves the time out when there is none, and offers Cancel again if it failed", async () => {
  const desktop = fakeClient([browser({ stage: "queued", live: false })]);
  desktop.client.control.mockRejectedValueOnce(new Error("no"));
  render(
    <AgentBrowserClientContext value={desktop.client}>
      <BrowserWaitLines chatId="c1" />
    </AgentBrowserClientContext>,
  );

  await userEvent.click(await screen.findByRole("button", { name: "Cancel" }));
  expect(screen.getByRole("button", { name: "Cancel" })).toBeTruthy();
  expect(screen.queryByText(/gives up/)).toBeNull();
});
