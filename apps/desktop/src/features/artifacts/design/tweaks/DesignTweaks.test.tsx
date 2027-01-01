// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import type { DesignHand } from "@/lib/api/design-hand";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { DesignViewer } from "../DesignViewer";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

// Frames are drawn only where the canvas has a size.
beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, "clientWidth", {
    configurable: true,
    get: () => 1000,
  });
  Object.defineProperty(HTMLElement.prototype, "clientHeight", {
    configurable: true,
    get: () => 800,
  });
});

afterEach(() => {
  cleanup();
  clearMocks();
});

const secret = "a".repeat(64);
const origin = "http://127.0.0.1:4000";
const session = {
  url: `${origin}/p/${secret}/index.html`,
  origin,
  token: secret,
  nonce: secret,
  linkNonce: secret,
  pages: ["index.html"],
};
const control = {
  screen: "payment",
  part: "Pay button",
  min: null,
  max: null,
  step: null,
  choices: [],
};
const design = {
  screens: [
    {
      id: "payment",
      title: "Payment",
      width: 340,
      height: 648,
      destination: { file: "index.html", query: "", hash: "" },
    },
  ],
  states: [],
  flows: [],
  controls: [
    {
      ...control,
      id: "height",
      title: "Height",
      variable: "--pay-height",
      kind: "length",
      min: 40,
      max: 64,
      step: 4,
    },
    {
      ...control,
      id: "fill",
      title: "Fill",
      variable: "--pay-fill",
      kind: "color",
      choices: [
        { value: "#1f5c48", title: "Fern" },
        { value: "#245478", title: "Ocean" },
      ],
    },
    {
      ...control,
      id: "gap",
      title: "Gap",
      variable: "--gap",
      kind: "number",
      min: 1,
      max: 4,
      step: 1,
    },
  ],
};
const found = (id: string, value: string | null) => ({
  id,
  file: "index.html",
  digest: "d",
  value,
});

/** The desktop: one draft, and what the screen's page holds. */
function backend({
  controls = design.controls as object[],
  screens = design.screens as object[],
} = {}) {
  let kept: object[][] = [];
  const calls: [string, Record<string, unknown>][] = [];
  const hand = (): DesignHand | null =>
    kept.length
      ? {
          artifact_id: "a",
          version_id: "v",
          version_number: 1,
          carried_from: null,
          choices: [],
          by: null,
          was: {},
          buttons: [],
          steps: [...kept] as DesignHand["steps"],
          redo: false,
        }
      : null;
  mockIPC((command, input) => {
    const given = (input ?? {}) as Record<string, unknown>;
    calls.push([command, given]);
    if (command === "artifact_design")
      return { status: "ready", design: { ...design, screens, controls } };
    if (command === "open_artifact_preview") return session;
    if (command === "design_controls")
      return [
        found("height", "48px"),
        found("fill", "#1f5c48"),
        found("gap", null),
      ];
    if (command === "design_hand") return hand();
    if (command === "design_hand_keep") {
      kept.push(given.edits as object[]);
      return hand();
    }
    if (command === "design_hand_drop") {
      kept = kept.slice(0, kept.length - (given.edits as object[]).length);
      return hand();
    }
    if (command === "design_hand_step") return hand();
    if (command === "design_waiting") return [];
    if (command === "agent_list") return [];
    return null;
  });
  const sent = (command: string) =>
    calls.filter(([name]) => name === command).map(([, args]) => args);
  return { sent };
}

/** The Design at its one screen, with its page live. */
async function atScreen() {
  render(
    <TestReads>
      <DesignViewer artifactId="a" versionId="v" screen="payment" />
    </TestReads>,
  );
  const frame = await waitFor(() => {
    const shown = document.querySelector("iframe");
    expect(shown).not.toBeNull();
    return shown!;
  });
  const post = vi.spyOn(frame.contentWindow!, "postMessage");
  /** The last message of a type the page got. */
  const got = (type: string) =>
    post.mock.calls
      .map(([data]) => data as { type: string })
      .reverse()
      .find((data) => data.type === type);
  return { got };
}

async function open() {
  fireEvent.click(await screen.findByRole("button", { name: "Tweaks" }));
  const panel = await screen.findByRole("region", { name: "Tweaks" });
  const height = await within(panel).findByRole<HTMLInputElement>("slider", {
    name: /Height/,
  });
  return { panel, height };
}

const height = {
  kind: "value",
  screen: "payment",
  file: "index.html",
  variable: "--pay-height",
  from: "48px",
  to: "60px",
  digest: "d",
};

describe("turning an Agent's controls", () => {
  it("shows the page at once and keeps one edit when let go", async () => {
    const desk = backend();
    const shown = await atScreen();
    const panel = await open();
    within(panel.panel).getByText("Payment · Pay button");
    within(panel.panel).getByText("Not found on this screen");

    fireEvent.input(panel.height, { target: { value: "56" } });
    fireEvent.input(panel.height, { target: { value: "60" } });
    await waitFor(() =>
      expect(shown.got("values-apply")).toMatchObject({
        values: [{ name: "--pay-height", value: "60px" }],
      }),
    );
    expect(desk.sent("design_hand_keep")).toEqual([]);

    fireEvent.change(panel.height);
    await screen.findByText("Changed the Pay button height");
    expect(desk.sent("design_hand_keep")).toEqual([
      { artifactId: "a", versionId: "v", edits: [height] },
    ]);

    fireEvent.click(screen.getByRole("button", { name: "Fill, Ocean" }));
    await waitFor(() =>
      expect(
        screen
          .getByRole("button", { name: "Fill, Ocean" })
          .getAttribute("aria-pressed"),
      ).toBe("true"),
    );
    expect(shown.got("values-apply")).toMatchObject({
      values: [
        { name: "--pay-height", value: "60px" },
        { name: "--pay-fill", value: "#245478" },
      ],
    });
  });

  it("keeps the arrows in the panel, beside another screen", async () => {
    const [payment] = design.screens;
    backend({
      screens: [payment!, { ...payment!, id: "done", title: "Done" }],
    });
    await atScreen();
    const panel = await open();

    for (const at of [
      panel.height,
      screen.getByRole("button", { name: "Fill, Ocean" }),
    ])
      fireEvent.keyDown(at, { key: "ArrowRight" });

    await new Promise((resolve) => setTimeout(resolve, 50));
    screen.getByRole("region", { name: "Tweaks" });
    screen.getByRole("button", { name: "Screens: Payment" });
  });

  it("undoes and redoes by keyboard on a single screen, also from a slider", async () => {
    const desk = backend();
    await atScreen();
    const panel = await open();
    fireEvent.input(panel.height, { target: { value: "60" } });
    fireEvent.change(panel.height);
    await screen.findByText("Changed the Pay button height");

    fireEvent.keyDown(panel.height, { key: "z", metaKey: true });
    fireEvent.keyDown(panel.height, {
      key: "z",
      metaKey: true,
      shiftKey: true,
    });

    await waitFor(() =>
      expect(desk.sent("design_hand_step")).toEqual([
        { artifactId: "a", back: true },
        { artifactId: "a", back: false },
      ]),
    );
  });

  it("takes back on Escape what it changed, and nothing else", async () => {
    const desk = backend();
    await atScreen();
    const panel = await open();
    fireEvent.input(panel.height, { target: { value: "60" } });
    fireEvent.change(panel.height);
    await screen.findByText("Changed the Pay button height");

    fireEvent.keyDown(panel.height, { key: "Escape" });

    await waitFor(() =>
      expect(screen.queryByText("Changed the Pay button height")).toBeNull(),
    );
    expect(desk.sent("design_hand_drop")).toEqual([
      { artifactId: "a", edits: [height] },
    ]);
    expect(screen.queryByRole("region", { name: "Tweaks" })).toBeNull();
  });

  it("offers nothing on a screen without controls", async () => {
    backend({ controls: [] });
    await atScreen();
    await screen.findByRole("button", { name: "Play" });
    expect(screen.queryByRole("button", { name: "Tweaks" })).toBeNull();
  });
});
