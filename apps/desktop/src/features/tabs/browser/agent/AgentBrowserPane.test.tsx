// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BridgeFailure } from "@/lib/api/bridge-failure";
import type { AgentBrowser } from "@/lib/api/agent-browsers";
import { ChatRowBrowser } from "./AgentBrowserLinks";
import { AgentBrowserPane } from "./AgentBrowserPane";
import { browser, fakeClient } from "./fake-client";
import { AgentBrowserClientContext } from "./store";

const context = { drawImage: vi.fn(), clearRect: vi.fn() };

beforeEach(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(
    context as unknown as CanvasRenderingContext2D,
  );
  vi.stubGlobal(
    "createImageBitmap",
    vi.fn(async () => ({ width: 800, height: 600, close: vi.fn() })),
  );
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

async function open(first: AgentBrowser = browser(), active = true) {
  const desktop = fakeClient([first]);
  const onClose = vi.fn();
  const pane = (front: boolean) => (
    <AgentBrowserClientContext value={desktop.client}>
      <AgentBrowserPane
        browserId="b1"
        agent={null}
        harness={{ id: "codex", name: "Codex" }}
        active={front}
        onClose={onClose}
      />
    </AgentBrowserClientContext>
  );
  const view = render(pane(active));
  await screen.findByRole("toolbar");
  return {
    ...desktop,
    onClose,
    user: userEvent.setup(),
    toBack: () => view.rerender(pane(false)),
    change: (over: Partial<AgentBrowser>) =>
      act(async () => desktop.change(browser(over))),
  };
}

const names = () =>
  screen.queryAllByRole("button").flatMap((button) => button.textContent || []);

describe("an agent's browser", () => {
  it("says each state in its own words and offers what can be done then", async () => {
    const pane = await open(browser({ doing: "Reading the page" }));
    const line = () => screen.getByRole("status").textContent;
    expect(screen.getByText("Live")).toBeTruthy();
    expect(screen.getByRole("toolbar").textContent).toContain(
      "localhost:5173/issues/43Build 82",
    );
    // The step shows, but is not read out every time it changes.
    expect(screen.getByText(/Reading the page…/)).toBeTruthy();
    expect(line()).toBe("Codex, Rename issue 43");
    expect(names()).toEqual(["Pause", "Take over", "Stop"]);

    await pane.change({
      holder: "nobody",
      closes_at: new Date(2026, 11, 31, 10, 32).getTime(),
    });
    expect(line()).toBe("Paused. Codex can’t act until you resume.");
    expect(screen.getByText(/Closes at 10:32/)).toBeTruthy();
    expect(screen.queryByText("Live")).toBeNull();
    expect(names()).toEqual(["Resume", "Take over", "Stop"]);

    await pane.change({ holder: "person", number: 2 });
    expect(line()).toBe("You have control. Codex sees nothing.");
    expect(names()).toEqual(["Hand back", "Stop"]);

    await pane.change({ holder: "agent", number: 3 });
    expect(line()).toBe(
      "Handed back. Codex looks at the page again before it acts.",
    );

    await pane.change({ holder: "nobody", returning: true });
    expect(line()).toBe("Handed back. Codex continues with its next message.");
    expect(names()).toEqual(["Take over", "Stop"]);

    await pane.change({ live: false });
    expect(screen.getByText("Picture lost", { selector: "p" })).toBeTruthy();
    expect(screen.queryByText("Live")).toBeNull();
    expect(names()).toEqual(["Stop"]);
    expect(screen.getByText(/keeps trying to reconnect/)).toBeTruthy();

    await pane.change({ stage: "queued", live: false });
    expect(
      screen.getByText("Waiting for a free browser…", { selector: "p" }),
    ).toBeTruthy();
    expect(names()).toEqual(["Stop"]);

    await pane.change({ stage: "opening", live: false });
    expect(
      screen.getByText(/isn’t signed in to anything of yours/),
    ).toBeTruthy();

    await pane.change({ stage: { ended: "closed" }, live: false });
    expect(screen.getByText("Codex is done", { selector: "p" })).toBeTruthy();
    expect(screen.getByRole("toolbar").textContent).toBe(
      "localhost:5173Build 82",
    );
    await pane.user.click(screen.getByRole("button", { name: "Close tab" }));
    expect(pane.onClose).toHaveBeenCalled();
  });

  it("tells whoever has control that nothing can be saved", async () => {
    const pane = await open(browser({ read_only: true }));
    const said = () => screen.getByRole("status").textContent;
    expect(screen.queryByText(/Nothing can be saved/)).toBeNull();
    await pane.change({ read_only: true, holder: "person" });
    expect(said()).toBe(
      "You have control. Codex sees nothing. Nothing can be saved here.",
    );
    expect(
      screen.getByText(/Nothing can be saved here/, { selector: ".ab-line" }),
    ).toBeTruthy();
  });

  it("marks a Chat only once its browser has a page", async () => {
    const desktop = fakeClient([browser({ stage: "queued" })]);
    render(
      <AgentBrowserClientContext value={desktop.client}>
        <ChatRowBrowser chatId={browser().chat} />
      </AgentBrowserClientContext>,
    );
    await act(async () => {});
    expect(screen.queryByText("Browser")).toBeNull();
    await act(async () => desktop.change(browser()));
    expect(screen.getByText("Browser")).toBeTruthy();
  });

  it("says the page in words for whoever asks", async () => {
    const pane = await open(browser({ doing: "Typing in Title" }));
    const toggle = screen.getByRole("button", { name: "Page as text" });
    expect(toggle.getAttribute("aria-pressed")).toBe("false");
    await pane.user.click(toggle);
    const text = () =>
      screen.queryByRole("group", { name: "Page as text" })?.textContent;
    expect(text()).toBe(
      `PageAcme TrackerAddress${browser().address}Task${browser().purpose}StateLiveNowTyping in Title…`,
    );

    await pane.change({ holder: "nobody" });
    expect(text()).toContain("StatePaused. Codex can’t act until you resume.");

    // While the person holds the page, nothing of it is said here.
    await pane.change({ holder: "person" });
    expect(text()).toBeUndefined();
    expect(screen.queryByRole("button", { name: "Page as text" })).toBeNull();
  });

  it("stops by keyboard without asking, and shows why a control failed", async () => {
    const pane = await open();
    pane.client.control.mockRejectedValueOnce(
      new BridgeFailure("not_found", "This browser is closed."),
    );
    screen.getByRole("button", { name: "Stop" }).focus();
    await pane.user.keyboard("{Enter}");
    expect(pane.client.control).toHaveBeenCalledWith("b1", "stop");
    expect((await screen.findByRole("alert")).textContent).toContain(
      "This browser is closed.",
    );
    // What failed just before the end is nothing to act on.
    await pane.change({ stage: { ended: "site_changed" }, live: false });
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("ignores the second click of a double click", async () => {
    const pane = await open();
    const button = (name: string) => screen.getByRole("button", { name });
    for (const name of ["Pause", "Take over", "Stop"])
      fireEvent.click(button(name), { detail: 2 });
    expect(pane.client.control).not.toHaveBeenCalled();
    await pane.user.click(button("Pause"));
    expect(pane.client.control).toHaveBeenCalledExactlyOnceWith("b1", "pause");
  });

  it("gives whoever was typing the pane when the browser ends", async () => {
    const pane = await open(browser({ holder: "person" }));
    act(() => screen.getByRole("textbox").focus());
    await pane.change({ stage: { ended: "failed" }, live: false });
    expect(document.activeElement).toBe(screen.getByRole("region"));
    expect(screen.getByRole("status").textContent).toBe(
      "The browser stopped working",
    );
  });

  it("asks the page's question, and answers only for the person", async () => {
    const question = { kind: "confirm", words: "Leave <b>this</b> page?" };
    const pane = await open(browser({ question }));
    // Its words can look like ticketd's own.
    expect(
      screen.getByText("The page asks: Leave <b>this</b> page?"),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "OK" })).toBeNull();
    await pane.change({ question, holder: "person" });
    expect(screen.getByRole("status").textContent).toBe(
      "The page asks: Leave <b>this</b> page?",
    );
    await pane.user.click(screen.getByRole("button", { name: "OK" }));
    expect(pane.client.control).toHaveBeenCalledWith("b1", "yes");
  });

  it("draws pictures, clears a lost one, and stops watching at the back", async () => {
    const pane = await open();
    await vi.waitFor(() => expect(pane.client.watch).toHaveBeenCalled());
    const viewer = pane.client.watch.mock.calls[0]![0].viewer;

    await act(async () => pane.picture({ number: 1, jpeg: btoa("jpeg") }));
    await vi.waitFor(() =>
      expect(pane.client.drawn).toHaveBeenCalledWith(viewer, 1),
    );
    expect(context.drawImage).toHaveBeenCalled();

    context.clearRect.mockClear();
    await act(async () => pane.picture({ number: 2, jpeg: null }));
    expect(context.clearRect).toHaveBeenCalled();
    await vi.waitFor(() =>
      expect(pane.client.drawn).toHaveBeenCalledWith(viewer, 2),
    );

    context.clearRect.mockClear();
    vi.mocked(createImageBitmap).mockRejectedValueOnce(new Error("broken"));
    await act(async () => pane.picture({ number: 3, jpeg: btoa("broken") }));
    await vi.waitFor(() => expect(context.clearRect).toHaveBeenCalled());

    pane.toBack();
    await vi.waitFor(() =>
      expect(pane.client.unwatch).toHaveBeenCalledWith(viewer),
    );
  });
});

describe("actual size", () => {
  const zoom = () => screen.queryByRole("button", { name: "Actual size" });
  const frame = () => screen.getByRole("img").parentElement!;

  it("is offered only over a picture, and changes the view alone", async () => {
    const pane = await open();
    await vi.waitFor(() => expect(pane.client.watch).toHaveBeenCalled());
    expect(zoom()).toBeNull();

    await act(async () => pane.picture({ number: 1, jpeg: btoa("jpeg") }));
    expect(screen.queryByRole("group", { name: /actual size/ })).toBeNull();
    await pane.user.click(zoom()!);
    expect(zoom()!.getAttribute("aria-pressed")).toBe("true");
    expect(frame().style.width).toBe("800px");
    const view = screen.getByRole("group", { name: "Page at actual size" });
    expect(view.tabIndex).toBe(0);
    expect(pane.client.input).not.toHaveBeenCalled();
    expect(pane.client.control).not.toHaveBeenCalled();

    await act(async () => pane.picture({ number: 2, jpeg: null }));
    expect(zoom()).toBeNull();
    await act(async () => pane.picture({ number: 3, jpeg: btoa("jpeg") }));
    await pane.change({ live: false });
    expect(zoom()).toBeNull();
  });
});
