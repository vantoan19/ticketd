// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DesignViewer } from "./DesignViewer";
import { WorkspaceChangeProvider } from "@/lib/workspace-change";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  clearMocks();
});

const at = (hash: string) => ({ file: "index.html", query: "", hash });
const design = {
  screens: ["Bag", "Payment"].map((title) => ({
    id: title,
    title,
    width: 340,
    height: 648,
    destination: at(title),
  })),
  states: [
    {
      id: "declined",
      title: "Card declined",
      screen: "Payment",
      destination: at("declined"),
    },
  ],
  flows: [],
};
const secret = "a".repeat(64);
const session = {
  url: `http://127.0.0.1:4000/p/${secret}/index.html`,
  origin: "http://127.0.0.1:4000",
  token: secret,
  nonce: secret,
  linkNonce: secret,
  pages: ["index.html"],
};

describe("DesignViewer", () => {
  it("shows the ordinary preview and opens nothing without a usable list", async () => {
    const asked: string[] = [];
    mockIPC((command) => {
      asked.push(command);
      return { status: "none" };
    });
    render(
      <DesignViewer artifactId="a" versionId="v" fallback={<p>Plain</p>} />,
    );
    await screen.findByText("Plain");
    expect(asked).toEqual(["artifact_design"]);
  });

  it("opens a state from the outline and keeps it through Focus", async () => {
    mockIPC((command) =>
      command === "artifact_design"
        ? { status: "ready", design }
        : command === "open_artifact_preview"
          ? session
          : null,
    );
    render(<DesignViewer artifactId="a" versionId="v" />);
    await screen.findByRole("navigation", { name: "Design outline" });
    fireEvent.click(
      screen.getByRole("button", { name: "Card declined", hidden: false }),
    );
    fireEvent.click(screen.getByRole("radio", { name: "Focus" }));
    screen.getByRole("navigation", { name: "Design outline" });
    expect(
      screen.getByRole("combobox", { name: "Screens and states" }).textContent,
    ).toContain("Card declined");
  });
});

const MINUTE = 60_000;

/** A desktop whose previews end after 30 idle minutes, as the real one does. */
function previewBackend(shown: typeof design = design) {
  const desktop = {
    opened: 0,
    usedAt: 0,
    renewals: 0,
    closed: [] as string[],
    /** The preview ended without the viewer: the computer slept, for one. */
    ended: false,
    removed: false,
    token: () => String(desktop.opened).repeat(64),
    live: () => !desktop.ended && Date.now() - desktop.usedAt < 30 * MINUTE,
  };
  mockIPC((command, args) => {
    const { token } = (args ?? {}) as { token?: string };
    if (command === "artifact_design")
      return { status: "ready", design: shown };
    if (command === "open_artifact_preview") {
      if (desktop.removed)
        throw { code: "failed", message: "its File was removed" };
      desktop.opened += 1;
      desktop.usedAt = Date.now();
      desktop.ended = false;
      return {
        ...session,
        url: `${session.origin}/p/${desktop.token()}/index.html`,
        token: desktop.token(),
      };
    }
    if (command === "renew_html_preview") {
      desktop.renewals += 1;
      if (desktop.removed || token !== desktop.token() || !desktop.live())
        return false;
      desktop.usedAt = Date.now();
      return true;
    }
    if (command === "close_html_preview") desktop.closed.push(token!);
    return null;
  });
  return desktop;
}

const pages = () =>
  [...document.querySelectorAll("iframe.design-page")].map((frame) =>
    frame.getAttribute("src"),
  );

const wait = (minutes: number) =>
  act(() => vi.advanceTimersByTimeAsync(minutes * MINUTE));

describe("an open DesignViewer", () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    // Frames are drawn only in a view that has a size.
    for (const side of ["clientWidth", "clientHeight"] as const)
      vi.spyOn(HTMLElement.prototype, side, "get").mockReturnValue(1000);
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  const open = async () => {
    const view = render(<DesignViewer artifactId="a" versionId="v" />);
    await screen.findByRole("navigation", { name: "Design outline" });
    fireEvent.click(screen.getByRole("button", { name: "Card declined" }));
    fireEvent.click(screen.getByRole("radio", { name: "Focus" }));
    return view;
  };

  it("addresses a page in a folder part by part, also while playing", async () => {
    const file = "pages/pay #1.html";
    previewBackend({
      ...design,
      screens: design.screens.map((each) => ({
        ...each,
        destination: { ...each.destination, file },
      })),
      states: [],
    });
    render(<DesignViewer artifactId="a" versionId="v" />);
    await screen.findByRole("navigation", { name: "Design outline" });
    const address = `${session.origin}/p/${"1".repeat(64)}/pages/pay%20%231.html`;
    expect(pages()).toEqual([`${address}#Bag`, `${address}#Payment`]);
    fireEvent.click(screen.getByRole("button", { name: "Play" }));
    expect(pages()).toEqual([`${address}#Bag`]);
  });

  it("keeps its preview past 30 minutes and lets it end once closed", async () => {
    const desktop = previewBackend();
    const view = await open();
    const [page] = pages();
    await wait(120);
    expect(desktop.live()).toBe(true);
    expect(desktop.opened).toBe(1);
    expect(pages()).toEqual([page]);
    view.unmount();
    const renewals = desktop.renewals;
    await wait(120);
    expect(desktop.renewals).toBe(renewals);
    expect(desktop.closed).toContain(desktop.token());
  });

  it("opens a new preview at the same screen when the old one ended", async () => {
    const desktop = previewBackend();
    await open();
    desktop.ended = true;
    await wait(10);
    expect(desktop.opened).toBe(2);
    expect(pages()).toEqual([
      `${session.origin}/p/${"2".repeat(64)}/index.html#declined`,
    ]);
    expect(
      screen.getByRole("combobox", { name: "Screens and states" }).textContent,
    ).toContain("Card declined");
  });

  it("stays closed and says so once its File was removed", async () => {
    const desktop = previewBackend();
    await open();
    desktop.removed = true;
    await wait(10);
    screen.getByText("Couldn't open this Design");
    screen.getByText(/no longer available/);
    expect(pages()).toEqual([]);
    const renewals = desktop.renewals;
    await wait(120);
    expect(desktop.renewals).toBe(renewals);
    expect(desktop.opened).toBe(1);
  });

  it("drops its pages as soon as the Workspace says their File is gone", async () => {
    const desktop = previewBackend();
    const viewer = (change: number) => (
      <WorkspaceChangeProvider value={change}>
        <DesignViewer artifactId="a" versionId="v" />
      </WorkspaceChangeProvider>
    );
    const view = render(viewer(0));
    await screen.findByRole("navigation", { name: "Design outline" });
    expect(pages()).not.toEqual([]);
    desktop.removed = true;
    view.rerender(viewer(1));
    await screen.findByText(/no longer available/);
    expect(pages()).toEqual([]);
    expect(desktop.opened).toBe(1);
  });
});
