// @vitest-environment jsdom
import { useRef } from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import {
  useHtmlPreviewBridge,
  type HtmlPreviewBridgeCallbacks,
} from "./html-preview-bridge";

const session: HtmlPreviewSession = {
  origin: "http://127.0.0.1:43100",
  url: "http://127.0.0.1:43100/p/" + "a".repeat(64) + "/index.html",
  token: "a".repeat(64),
  nonce: "b".repeat(64),
  linkNonce: "d".repeat(64),
  pages: ["index.html", "boards/Team space.html"],
};

function Viewer({ callbacks }: { callbacks: HtmlPreviewBridgeCallbacks }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const bridge = useHtmlPreviewBridge(session, frame, callbacks);
  return (
    <>
      <button type="button">Viewer control</button>
      <button type="button" onClick={() => bridge.find("example")}>
        Find example
      </button>
      <button type="button" onClick={() => bridge.find("example", 1)}>
        Next example
      </button>
      <button type="button" onClick={() => bridge.clearFind()}>
        Clear Find
      </button>
      <button type="button" onClick={bridge.checkLocation}>
        Check location
      </button>
      <iframe aria-label="Report" ref={frame} src={session.url} />
    </>
  );
}

function previewFrame() {
  const frame = screen.getByLabelText("Report");
  if (!(frame instanceof HTMLIFrameElement) || !frame.contentWindow)
    throw new Error("The report frame is unavailable.");
  const source = frame.contentWindow;
  return {
    frame,
    send(data: Record<string, unknown>, overrides: MessageEventInit = {}) {
      fireEvent(
        window,
        new MessageEvent("message", {
          origin: session.origin,
          source,
          data: {
            ...((data.type === "location" ||
              data.type === "location-confirmed") && {
              documentId: "e".repeat(32),
            }),
            ...data,
            nonce: session.nonce,
          },
          ...overrides,
        }),
      );
    },
  };
}

test("an external link prompt requires an eligible request from the active preview", () => {
  const requestExternalLink = vi.fn();
  const view = render(
    <Viewer callbacks={{ onRequestExternalLink: requestExternalLink }} />,
  );
  const { frame, send } = previewFrame();
  const url = "https://example.test/preview-reference";
  const request = { type: "open-external", url };
  const message = { ...request, linkNonce: session.linkNonce };
  const activation = { isActive: false, hasBeenActive: false };
  Object.defineProperty(navigator, "userActivation", {
    configurable: true,
    value: activation,
  });
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(true);

  try {
    frame.focus();
    send(message);
    activation.isActive = true;
    focus.mockReturnValue(false);
    send(message);
    focus.mockReturnValue(true);
    send(request);
    send({ ...request, linkNonce: session.nonce });
    send(message, { source: window });
    send(message, { origin: "https://example.test" });
    send(message, { data: { ...message, nonce: "c".repeat(64) } });
    send({ ...message, url: "file:///synthetic" });
    send({ ...message, url: "https://reader:secret@example.test/" });
    send({ ...message, url: "https://example.test/%not-escaped" });
    send({ ...message, url: "mailto://example.test/" });
    send({ ...message, url: "mailto:" });
    frame.setAttribute("inert", "");
    send(message);
    frame.removeAttribute("inert");
    expect(requestExternalLink).not.toHaveBeenCalled();

    // The host can keep its active element after a genuine WebKitGTK click.
    screen.getByRole("button", { name: "Viewer control" }).focus();
    send(request);
    expect(requestExternalLink).not.toHaveBeenCalled();

    send(message);
    send(message);
    expect(requestExternalLink).toHaveBeenCalledExactlyOnceWith(url);
  } finally {
    view.unmount();
    focus.mockRestore();
    Reflect.deleteProperty(navigator, "userActivation");
  }
});

test("the current preview reports only supported keys and bounded document metadata", () => {
  const onOpenFind = vi.fn();
  const onEscape = vi.fn();
  const onMetrics = vi.fn();
  const onLocation = vi.fn();
  const onLocationConfirmed = vi.fn();
  const onNavigate = vi.fn();
  const onPageFailure = vi.fn();
  const view = render(
    <Viewer
      callbacks={{
        onOpenFind,
        onEscape,
        onMetrics,
        onLocation,
        onLocationConfirmed,
        onNavigate,
        onPageFailure,
      }}
    />,
  );
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(true);

  try {
    const { frame, send } = previewFrame();
    send({ type: "open-find" });
    send({ type: "escape" });
    expect(onOpenFind).not.toHaveBeenCalled();
    expect(onEscape).not.toHaveBeenCalled();

    frame.focus();
    send({ type: "open-find", command: "unsafe" });
    send({ type: "navigate", path: "../outside.html" });
    send({ type: "escape", command: "unsafe" });
    send({
      type: "metrics",
      width: 1e100,
      height: 30,
      viewportWidth: 100,
      clientWidth: 100,
    });
    send({
      type: "metrics",
      width: 80,
      height: 30,
      viewportWidth: 100,
      clientWidth: 101,
    });
    send({ type: "location", path: "../outside.html" });
    send({
      type: "page-failed",
      path: "../outside.html",
      status: "unavailable",
    });
    send({ type: "page-failed", path: "index.html", status: "unknown" });
    expect(onOpenFind).not.toHaveBeenCalled();
    expect(onEscape).not.toHaveBeenCalled();
    expect(onMetrics).not.toHaveBeenCalled();
    expect(onLocation).not.toHaveBeenCalled();
    expect(onNavigate).not.toHaveBeenCalled();
    expect(onPageFailure).not.toHaveBeenCalled();

    send({ type: "open-find" });
    send({ type: "escape" });
    send({
      type: "metrics",
      width: 1440,
      height: 900,
      viewportWidth: 1100,
      clientWidth: 1085,
      shrinkRevision: 2,
    });
    send({ type: "location", path: "boards/Team space.html" });
    send({ type: "navigate", path: "boards/Team space.html" });
    send({ type: "page-failed", path: "index.html", status: "unavailable" });
    expect(onOpenFind).toHaveBeenCalledOnce();
    expect(onEscape).toHaveBeenCalledOnce();
    expect(onMetrics).toHaveBeenCalledExactlyOnceWith({
      width: 1440,
      height: 900,
      viewportWidth: 1100,
      clientWidth: 1085,
      shrinkRevision: 2,
    });
    expect(onLocation).toHaveBeenCalledExactlyOnceWith(
      "boards/Team space.html",
      "e".repeat(32),
    );
    expect(onPageFailure).toHaveBeenCalledExactlyOnceWith("index.html");
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith(
      "boards/Team space.html",
    );

    const post = vi.spyOn(frame.contentWindow!, "postMessage");
    fireEvent.click(screen.getByRole("button", { name: "Check location" }));
    expect(post).toHaveBeenLastCalledWith(
      { type: "check-location", nonce: session.nonce, requestId: 1 },
      session.origin,
    );
    send({ type: "location-confirmed", path: "index.html", requestId: 2 });
    const virtual = {
      type: "location-confirmed",
      path: "virtual/app",
      requestId: 1,
    };
    send(virtual, { source: window });
    send(virtual, { origin: "http://127.0.0.1:43099" });
    send(virtual, {
      data: { ...virtual, nonce: "c".repeat(64), documentId: "e".repeat(32) },
    });
    expect(onLocationConfirmed).not.toHaveBeenCalled();
    send(virtual);
    send({ type: "location-confirmed", path: "index.html", requestId: 1 });
    expect(onLocationConfirmed).toHaveBeenCalledExactlyOnceWith(
      undefined,
      "e".repeat(32),
    );
    fireEvent.click(screen.getByRole("button", { name: "Check location" }));
    send({ type: "location-confirmed", path: "index.html", requestId: 2 });
    expect(onLocationConfirmed).toHaveBeenLastCalledWith(
      "index.html",
      "e".repeat(32),
    );
    post.mockRestore();
  } finally {
    view.unmount();
    focus.mockRestore();
  }
});

test("Find sends commands to the preview origin and ignores stale or invalid results", () => {
  const onFindResult = vi.fn();
  const view = render(<Viewer callbacks={{ onFindResult }} />);
  const { frame, send } = previewFrame();
  if (!frame.contentWindow) throw new Error("The report frame is unavailable.");
  const post = vi.spyOn(frame.contentWindow, "postMessage");

  try {
    fireEvent.click(screen.getByRole("button", { name: "Find example" }));
    expect(post).toHaveBeenNthCalledWith(
      1,
      {
        type: "find",
        nonce: session.nonce,
        query: "example",
        direction: 0,
        requestId: 1,
      },
      session.origin,
    );
    fireEvent.click(screen.getByRole("button", { name: "Next example" }));
    expect(post).toHaveBeenNthCalledWith(
      2,
      {
        type: "find",
        nonce: session.nonce,
        query: "example",
        direction: 1,
        requestId: 2,
      },
      session.origin,
    );
    send({ type: "find-result", total: 5, current: 1, requestId: 1 });
    send({ type: "find-result", total: 3, current: 4, requestId: 2 });
    expect(onFindResult).not.toHaveBeenCalled();

    send({ type: "find-result", total: 5, current: 2, requestId: 2 });
    send({ type: "find-result", total: 5, current: 3, requestId: 2 });
    expect(onFindResult).toHaveBeenCalledExactlyOnceWith({
      total: 5,
      current: 2,
    });

    fireEvent.click(screen.getByRole("button", { name: "Clear Find" }));
    expect(post).toHaveBeenNthCalledWith(
      3,
      { type: "find-clear", nonce: session.nonce, requestId: 3 },
      session.origin,
    );
    send({ type: "find-result", total: 0, current: 0, requestId: 3 });
    expect(onFindResult).toHaveBeenNthCalledWith(2, { total: 0, current: 0 });
  } finally {
    post.mockRestore();
    view.unmount();
  }
});

function PlaceViewer({ callbacks }: { callbacks: HtmlPreviewBridgeCallbacks }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const bridge = useHtmlPreviewBridge(session, frame, callbacks);
  return (
    <>
      <button type="button" onClick={bridge.pickPlace}>
        Pick
      </button>
      <button type="button" onClick={bridge.stopPlace}>
        Stop
      </button>
      <button
        type="button"
        onClick={() => bridge.showPlace({ selector: "p", quote: "words" })}
      >
        Show
      </button>
      <iframe aria-label="Report" ref={frame} src={session.url} />
    </>
  );
}

test("a picked place is accepted once, only while the viewer asked for one", () => {
  const picked = vi.fn();
  const cancelled = vi.fn();
  cleanup();
  render(
    <PlaceViewer
      callbacks={{ onPlacePicked: picked, onPlaceCancelled: cancelled }}
    />,
  );
  const { frame, send } = previewFrame();
  const posted = vi.spyOn(frame.contentWindow!, "postMessage");
  const place = {
    type: "anchor-picked",
    selector: "p:nth-of-type(1)",
    quote: "words",
    heading: "",
    excerpt: "words",
  };

  send(place);
  expect(picked).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Pick" }));
  expect(posted).toHaveBeenLastCalledWith(
    { type: "anchor-pick", nonce: session.nonce },
    session.origin,
  );
  send({ ...place, quote: "x".repeat(3000) });
  expect(picked).not.toHaveBeenCalled();
  send(place);
  send(place);
  expect(picked).toHaveBeenCalledTimes(1);
  expect(picked).toHaveBeenCalledWith({
    selector: "p:nth-of-type(1)",
    quote: "words",
    heading: "",
    excerpt: "words",
  });

  fireEvent.click(screen.getByRole("button", { name: "Pick" }));
  send({ type: "anchor-cancelled" });
  expect(cancelled).toHaveBeenCalledTimes(1);
});

test("showing a place reports whether the page still has it", () => {
  const shown = vi.fn();
  cleanup();
  render(<PlaceViewer callbacks={{ onPlaceShown: shown }} />);
  const { send } = previewFrame();

  fireEvent.click(screen.getByRole("button", { name: "Show" }));
  send({ type: "anchor-shown", requestId: 99, found: true });
  expect(shown).not.toHaveBeenCalled();
  send({ type: "anchor-shown", requestId: 1, found: false });
  expect(shown).toHaveBeenCalledWith(false, undefined);
});
