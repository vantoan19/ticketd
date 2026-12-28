// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createRef } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { StatusLineRegion } from "@/components/ui/status-line";
import type { Attachment, HtmlPreviewSession } from "@/lib/api/attachments";
import { BridgeFailure } from "@/lib/api/bridge-failure";
import {
  HtmlStage,
  type HtmlPlacing,
  type HtmlStageCommands,
} from "./HtmlStage";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("./pdf-document", () => ({
  openPdf: vi.fn(),
  PdfUnreadable: class PdfUnreadable extends Error {},
}));

const file: Attachment = {
  id: "report",
  display_name: "Report",
  original_filename: "report.html",
  size_bytes: 4320,
  kind: "local_snapshot",
  locator: "report/bytes/report.html",
};
const session: HtmlPreviewSession = {
  origin: "http://127.0.0.1:43000",
  url: "http://127.0.0.1:43000/p/" + "a".repeat(64) + "/index.html",
  token: "a".repeat(64),
  nonce: "b".repeat(64),
  linkNonce: "e".repeat(64),
  pages: ["index.html", "detail.html"],
};
const newSession: HtmlPreviewSession = {
  ...session,
  url: session.url.replace(session.token, "c".repeat(64)),
  token: "c".repeat(64),
  nonce: "d".repeat(64),
  linkNonce: "f".repeat(64),
};
const confirmation = { name: "Open external link?" };
const externalUrl = "https://example.test/preview-reference";
const launchCalls = () =>
  vi
    .mocked(invoke)
    .mock.calls.filter(([name]) => name === "open_html_preview_link");

let clock = 0;
beforeEach(() => {
  clock = 0;
  const now = performance.now.bind(performance);
  vi.spyOn(performance, "now").mockImplementation(() => now() + clock);
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  Object.defineProperty(navigator, "userActivation", {
    configurable: true,
    value: { isActive: true, hasBeenActive: true },
  });
  vi.mocked(invoke).mockImplementation(async (name) =>
    name === "open_html_preview" ? session : null,
  );
});
afterEach(() => {
  cleanup();
  Reflect.deleteProperty(navigator, "userActivation");
  vi.restoreAllMocks();
  vi.resetAllMocks();
});

function report() {
  return screen.findByLabelText<HTMLIFrameElement>("Report: Report");
}

function send(
  frame: HTMLIFrameElement,
  data: Record<string, unknown>,
  activeSession = session,
) {
  if (!frame.contentWindow) throw new Error("The report frame is unavailable.");
  fireEvent(
    window,
    new MessageEvent("message", {
      origin: activeSession.origin,
      source: frame.contentWindow,
      data: { ...data, nonce: activeSession.nonce },
    }),
  );
}

function requestLink(
  frame: HTMLIFrameElement,
  url = externalUrl,
  activeSession = session,
) {
  frame.focus();
  send(
    frame,
    { type: "open-external", url, linkNonce: activeSession.linkNonce },
    activeSession,
  );
}

function preview(attempt = 0) {
  return (
    <HtmlStage
      workspace="workspace"
      file={file}
      attempt={attempt}
      onRetry={vi.fn()}
    />
  );
}

test("reading position commands stay bound to the live report frame", async () => {
  const commands = createRef<HtmlStageCommands>();
  render(
    <HtmlStage
      workspace="workspace"
      file={file}
      attempt={0}
      commands={commands}
      onRetry={vi.fn()}
    />,
  );
  const frame = await report();
  send(frame, {
    type: "location",
    path: "index.html",
    documentId: "e".repeat(32),
  });
  const post = vi.spyOn(frame.contentWindow!, "postMessage");
  const capture = commands.current?.captureReadingPosition();
  expect(capture).toBeInstanceOf(Promise);
  expect(post).toHaveBeenCalledWith(
    { type: "save-reading-position", requestId: 1, nonce: session.nonce },
    session.origin,
  );
  let acknowledged = false;
  void capture?.then(() => {
    acknowledged = true;
  });
  send(frame, { type: "reading-position-saved", requestId: 2 });
  await Promise.resolve();
  expect(acknowledged).toBe(false);
  send(frame, { type: "reading-position-saved", requestId: 1 });
  await capture;
  expect(acknowledged).toBe(true);
  commands.current?.restoreReadingPosition();
  expect(post).toHaveBeenCalledWith(
    { type: "restore-reading-position", nonce: session.nonce },
    session.origin,
  );
  expect(await report()).toBe(frame);
});

test("a wide, tall HTML report stays hidden until its fitted layout is ready", async () => {
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(432);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(632);
  render(preview());
  const frame = await report();
  const page = frame.parentElement;
  if (!page) throw new Error("The report page is unavailable.");
  const metrics = (width: number, viewportWidth: number) =>
    send(frame, {
      type: "metrics",
      width,
      height: 1_000_001,
      viewportWidth,
      clientWidth: viewportWidth,
    });

  send(frame, {
    type: "location",
    path: "index.html",
    documentId: "e".repeat(32),
  });
  expect(getComputedStyle(page).visibility).toBe("hidden");
  expect(screen.getByRole("status", { name: "Loading preview" })).toBeTruthy();
  metrics(800, 400);
  expect(getComputedStyle(page).visibility).toBe("hidden");
  metrics(960, 800);
  expect(getComputedStyle(page).visibility).toBe("hidden");
  metrics(960, 960);
  expect(getComputedStyle(page).visibility).toBe("visible");
  expect(screen.queryByRole("status", { name: "Loading preview" })).toBeNull();
  expect(page.style.width).toBe("400px");
  expect(frame.style.width).toBe("960px");
});

test.each([
  [
    "HTTPS://EXAMPLE.TEST:443/assets/../preview%20reference?view=all#report",
    "https://example.test/preview%20reference?view=all#report",
  ],
  [
    "MAILTO:reader@example.test?subject=été",
    "mailto:reader@example.test?subject=%C3%A9t%C3%A9",
  ],
])(
  "an external request shows %s and only Open link launches its displayed destination",
  async (url, destination) => {
    render(preview());
    const frame = await report();
    requestLink(frame, url);

    const prompt = within(screen.getByRole("region", confirmation));
    const shown = prompt.getByText(destination);
    expect(shown.closest("a")).toBeNull();
    expect(frame.closest("[inert]")).not.toBeNull();
    expect(document.activeElement).toBe(
      prompt.getByRole("button", { name: "Cancel" }),
    );
    expect(launchCalls()).toEqual([]);

    clock += 1_001;
    send(frame, {
      type: "open-external",
      url: "https://elsewhere.test/",
      linkNonce: session.linkNonce,
    });
    expect(prompt.getByText(destination)).toBe(shown);
    expect(launchCalls()).toEqual([]);

    const open = prompt.getByRole("button", { name: "Open link" });
    open.focus();
    expect(fireEvent.keyDown(open, { key: "Enter", repeat: true })).toBe(false);
    expect(launchCalls()).toEqual([]);
    fireEvent.click(open);
    fireEvent.click(open);
    expect(launchCalls()).toEqual([
      [
        "open_html_preview_link",
        { token: session.token, url: shown.textContent },
      ],
    ]);
    expect(screen.queryByRole("region", confirmation)).toBeNull();
  },
);

test("Enter on Cancel and Escape leave the report and Find intact", async () => {
  const user = userEvent.setup();
  render(preview());
  const frame = await report();
  fireEvent.click(screen.getByRole("button", { name: "Find in page" }));
  const find = screen.getByRole<HTMLInputElement>("textbox", {
    name: "Find in page",
  });
  fireEvent.change(find, { target: { value: "report text" } });
  requestLink(frame);
  await user.keyboard("{Enter}");
  expect(screen.queryByRole("region", confirmation)).toBeNull();
  expect(document.activeElement).toBe(frame);
  expect(find.value).toBe("report text");

  clock += 1_001;
  requestLink(frame);
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("region", confirmation)).toBeNull();
  expect(document.activeElement).toBe(frame);
  expect(find.value).toBe("report text");
  expect(launchCalls()).toEqual([]);
});

test("a rate-limited launch explains how to retry from the report", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "open_html_preview") return session;
    if (command === "open_html_preview_link")
      throw new BridgeFailure(
        "rate_limited",
        "Wait a moment before opening another preview link.",
      );
    return null;
  });
  render(<StatusLineRegion>{preview()}</StatusLineRegion>);
  const frame = await report();
  requestLink(frame);
  fireEvent.click(screen.getByRole("button", { name: "Open link" }));

  expect(
    await screen.findByText(
      "Wait a moment, then follow the preview link again.",
    ),
  ).toBeTruthy();
  expect(screen.queryByRole("region", confirmation)).toBeNull();
  expect(frame.closest("[inert]")).toBeNull();
  expect(launchCalls()).toHaveLength(1);
});

test("document changes and a renewed lease discard an unresolved link", async () => {
  const open = vi.fn().mockReturnValueOnce(session).mockReturnValue(newSession);
  vi.mocked(invoke).mockImplementation(async (name) =>
    name === "open_html_preview" ? open() : null,
  );
  const view = render(preview());
  const frame = await report();
  send(frame, {
    type: "location",
    path: "index.html",
    documentId: "e".repeat(32),
  });
  requestLink(frame);
  const oldOpen = screen.getByRole("button", { name: "Open link" });
  send(frame, {
    type: "location",
    path: "detail.html",
    documentId: "f".repeat(32),
  });
  expect(screen.queryByRole("region", confirmation)).toBeNull();

  clock += 1_001;
  requestLink(frame);
  const reloadedOpen = screen.getByRole("button", { name: "Open link" });
  fireEvent.click(screen.getByRole("button", { name: "Reload preview" }));
  const reloaded = await report();
  expect(reloaded.getAttribute("src")).toBe(
    newSession.url.replace("index.html", "detail.html"),
  );
  expect(screen.queryByRole("region", confirmation)).toBeNull();
  fireEvent.click(oldOpen);
  fireEvent.click(reloadedOpen);

  clock += 1_001;
  requestLink(reloaded, externalUrl, newSession);
  expect(screen.getByRole("region", confirmation)).toBeTruthy();
  view.rerender(preview(1));
  expect(screen.queryByRole("region", confirmation)).toBeNull();
  await report();
  expect(launchCalls()).toEqual([]);
});

test("a report canvas follows the active document's browser canvas", async () => {
  render(preview());
  const frame = await report();
  const page = frame.parentElement;
  if (!page) throw new Error("The report page is unavailable.");
  const first = "e".repeat(32);
  const second = "f".repeat(32);
  const reportCanvas = (documentId: string, color: string) =>
    send(frame, {
      type: "metrics",
      width: 800,
      height: 600,
      viewportWidth: 800,
      clientWidth: 800,
      canvas: { documentId, color },
    });

  send(frame, { type: "location", path: "index.html", documentId: first });
  reportCanvas(first, "rgb(255, 255, 255)");
  expect(page.style.backgroundColor).toBe("rgb(255, 255, 255)");

  send(frame, { type: "location", path: "detail.html", documentId: second });
  reportCanvas(first, "rgb(255, 255, 255)");
  expect(page.style.backgroundColor).toBe("");
  reportCanvas(second, "rgb(30, 30, 30)");
  expect(page.style.backgroundColor).toBe("rgb(30, 30, 30)");
  reportCanvas(second, "url(https://example.test/synthetic)");
  reportCanvas(second, "rgb(999, 0, 0)");
  expect(page.style.backgroundColor).toBe("rgb(30, 30, 30)");
});

function placing(overrides: Partial<HtmlPlacing> = {}): HtmlPlacing {
  return {
    picking: false,
    show: null,
    onPicked: vi.fn(),
    onPickEnded: vi.fn(),
    onShown: vi.fn(),
    ...overrides,
  };
}
const stage = (place: HtmlPlacing) => (
  <HtmlStage
    workspace="workspace"
    file={file}
    attempt={0}
    onRetry={vi.fn()}
    placing={place}
  />
);
const loaded = (frame: HTMLIFrameElement, path = "index.html") =>
  send(frame, { type: "location", path, documentId: "e".repeat(32) });

test("picking waits for the report and names the page the place is on", async () => {
  const picked = vi.fn();
  render(stage(placing({ picking: true, onPicked: picked })));
  const frame = await report();
  const post = vi.spyOn(frame.contentWindow!, "postMessage");
  loaded(frame);
  expect(post).toHaveBeenCalledWith(
    { type: "anchor-pick", nonce: session.nonce },
    session.origin,
  );
  send(frame, {
    type: "anchor-picked",
    selector: "p",
    quote: "words",
    heading: "H",
    excerpt: "words",
  });
  expect(picked).toHaveBeenCalledWith({
    page: "index.html",
    selector: "p",
    quote: "words",
    heading: "H",
    excerpt: "words",
  });
});

test("a place on another page of the bundle is opened there, then outlined", async () => {
  const shown = vi.fn();
  const place = { page: "detail.html", selector: "p", quote: "words" };
  render(stage(placing({ show: place, onShown: shown })));
  loaded(await report());
  await vi.waitFor(() =>
    expect(screen.getByLabelText("Report: Report")).toHaveProperty(
      "src",
      expect.stringContaining("detail.html"),
    ),
  );
  const next = await report();
  const post = vi.spyOn(next.contentWindow!, "postMessage");
  loaded(next, "detail.html");
  await vi.waitFor(() =>
    expect(post).toHaveBeenCalledWith(
      {
        type: "anchor-show",
        requestId: 1,
        selector: "p",
        quote: "words",
        nonce: session.nonce,
      },
      session.origin,
    ),
  );
  send(next, { type: "anchor-shown", requestId: 1, found: true });
  expect(shown).toHaveBeenCalledWith(true, undefined);
});

test("a place on a page the bundle no longer has is reported as not found", async () => {
  const shown = vi.fn();
  const place = { page: "gone.html", selector: "p", quote: "words" };
  render(stage(placing({ show: place, onShown: shown })));
  loaded(await report());
  await vi.waitFor(() => expect(shown).toHaveBeenCalledWith(false));
});
