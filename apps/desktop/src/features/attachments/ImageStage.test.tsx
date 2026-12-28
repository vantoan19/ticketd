// @vitest-environment jsdom
import { useRef, type KeyboardEvent } from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { fitScale, type Size } from "./image-layout";
import { ImageStage } from "./ImageStage";
import type { Attachment } from "@/lib/api/attachments";

afterEach(cleanup);

const file: Attachment = {
  id: "shot-1",
  display_name: "refund-after-fix.png",
  original_filename: "refund-after-fix.png",
  size_bytes: 4096,
  kind: "local_snapshot",
  locator: "shot-1/bytes/refund-after-fix.png",
};

/** `bars` is the room its scrollbars take while the picture is wider than the stage. */
function Stage({
  width,
  height,
  bars = 0,
  ...known
}: Size & {
  bars?: number;
  size?: Size;
  onNaturalSize?: (size: Size) => void;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const keys = useRef<((event: KeyboardEvent) => void) | null>(null);
  return (
    <div
      ref={(node) => {
        scroller.current = node;
        if (!node) return;
        const taken = () => {
          const drawn = node.querySelector("img")?.style.width ?? "";
          return Number.parseFloat(drawn) > width ? bars : 0;
        };
        Object.defineProperties(node, {
          clientWidth: { get: () => width - taken() },
          clientHeight: { get: () => height - taken() },
        });
      }}
      data-testid="stage"
      tabIndex={-1}
      onKeyDown={(event) => keys.current?.(event)}
    >
      <ImageStage
        {...known}
        file={file}
        url="attachment-media://localhost/w/shot-1"
        onError={() => {}}
        scrollerRef={scroller}
        keysRef={keys}
      />
    </div>
  );
}

function loaded(
  naturalSize = { width: 1600, height: 900 },
  stageSize = { width: 1064, height: 504 },
) {
  render(<Stage {...stageSize} />);
  const stage = screen.getByTestId("stage");
  const image = screen.getByRole("img", { name: file.display_name });
  Object.defineProperties(image, {
    naturalWidth: { value: naturalSize.width },
    naturalHeight: { value: naturalSize.height },
  });
  fireEvent.load(image);
  return { stage, image };
}
const zoomOf = () => screen.getByText(/%$/).textContent;

test("fit works out the scale that keeps a picture whole and never enlarges it", () => {
  const room = { width: 1000, height: 400 };
  expect(fitScale({ width: 1600, height: 900 }, room)).toBeCloseTo(400 / 900);
  expect(fitScale({ width: 400, height: 200 }, room)).toBe(1);
  // A docked viewer asks to enlarge a small picture, and it still has to fit.
  expect(fitScale({ width: 200, height: 100 }, room, 1.55)).toBe(1.55);
  expect(fitScale({ width: 400, height: 320 }, room, 1.55)).toBe(1.25);
  // A tiny picture is drawn at least 128px on its short side.
  expect(fitScale({ width: 32, height: 32 }, room)).toBe(4);
  // Before the stage is measured the picture is shown at its own size.
  expect(
    fitScale({ width: 400, height: 100 }, { width: -40, height: -92 }),
  ).toBe(1);
});

test("a picture whose size is known has its place before it loads", () => {
  const onNaturalSize = vi.fn();
  render(
    <Stage
      width={1064}
      height={504}
      size={{ width: 1600, height: 900 }}
      onNaturalSize={onNaturalSize}
    />,
  );
  const image = screen.getByRole("img", { name: file.display_name });
  expect(zoomOf()).toBe("44%");
  expect(Number.parseFloat(image.style.width)).toBeCloseTo((1600 * 400) / 900);
  expect(image.hasAttribute("data-unsized")).toBe(false);
  expect(image.hasAttribute("data-loading")).toBe(true);
  Object.defineProperties(image, {
    naturalWidth: { value: 1600 },
    naturalHeight: { value: 900 },
  });
  fireEvent.load(image);
  expect(image.hasAttribute("data-loading")).toBe(false);
  // Nothing new to tell, so the pane around the picture is not drawn again.
  expect(onNaturalSize).not.toHaveBeenCalled();
});

test("a picture's room is measured without the scrollbars its full size would bring", () => {
  render(
    <Stage
      width={700}
      height={692}
      bars={10}
      size={{ width: 2560, height: 1600 }}
    />,
  );
  const image = screen.getByRole("img", { name: file.display_name });
  expect(Number.parseFloat(image.style.width)).toBe(700 - 2 * 32);
});

test("opening a picture sets its source once, so it loads once", () => {
  const set = vi.spyOn(HTMLImageElement.prototype, "setAttribute");
  render(<Stage width={1064} height={504} />);
  expect(set.mock.calls.filter(([name]) => name === "src")).toHaveLength(1);
  set.mockRestore();
});

test("a photo turned upright as it loads takes its new sides", () => {
  const onNaturalSize = vi.fn();
  render(
    <Stage
      width={1064}
      height={504}
      size={{ width: 1600, height: 900 }}
      onNaturalSize={onNaturalSize}
    />,
  );
  const image = screen.getByRole("img", { name: file.display_name });
  Object.defineProperties(image, {
    naturalWidth: { value: 900 },
    naturalHeight: { value: 1600 },
  });
  fireEvent.load(image);
  expect(onNaturalSize).toHaveBeenCalledWith({ width: 900, height: 1600 });
  expect(zoomOf()).toBe("25%");
});

test("a picture sits above a zoom bar, and Fit is pressed until it is zoomed", () => {
  loaded();
  const group = screen.getByRole("group", { name: "Zoom" });
  expect(group).toBeTruthy();
  expect(screen.getByRole("button", { name: "Zoom out" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Zoom in" })).toBeTruthy();
  const fit = screen.getByRole("button", { name: "Fit" });
  expect(fit.getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
  expect(fit.getAttribute("aria-pressed")).toBe("false");
  fireEvent.click(fit);
  expect(fit.getAttribute("aria-pressed")).toBe("true");
});

test("clicking the picture toggles between Fit and 100%", () => {
  const { image } = loaded();
  const fit = screen.getByRole("button", { name: "Fit" });
  fireEvent.click(image);
  expect(zoomOf()).toBe("100%");
  expect(image.style.width).toBe("1600px");
  expect(fit.getAttribute("aria-pressed")).toBe("false");
  fireEvent.click(image);
  expect(fit.getAttribute("aria-pressed")).toBe("true");
});

test("Fit draws within the available height when the width falls between pixels", () => {
  const natural = { width: 1040, height: 760 };
  const { image } = loaded(natural, { width: 1272, height: 777 });
  fireEvent.click(image);
  fireEvent.click(screen.getByRole("button", { name: "Fit" }));

  const fittedWidth = Number.parseFloat(image.style.width);
  const availableHeight = 673;
  expect(fittedWidth).toBeLessThanOrEqual(
    natural.width * (availableHeight / natural.height),
  );
  expect(zoomOf()).toBe("89%");
});

test("dragging a zoomed picture pans both axes and keeps the current zoom", () => {
  const { stage, image } = loaded();
  Object.defineProperties(stage, {
    scrollWidth: { value: 1680 },
    scrollHeight: { value: 992 },
  });
  Object.defineProperty(image, "setPointerCapture", { value: () => {} });
  fireEvent.click(image);
  const left = stage.scrollLeft;
  const top = stage.scrollTop;

  const pointer = { pointerId: 1, pointerType: "mouse", button: 0 };
  fireEvent.pointerDown(image, { ...pointer, clientX: 300, clientY: 250 });
  fireEvent.pointerMove(image, { ...pointer, clientX: 260, clientY: 230 });
  fireEvent.pointerMove(stage, { ...pointer, clientX: 220, clientY: 190 });
  fireEvent.pointerUp(stage, { ...pointer, clientX: 220, clientY: 190 });
  fireEvent.click(image);

  expect(stage.scrollLeft).toBe(left + 80);
  expect(stage.scrollTop).toBe(top + 60);
  expect(zoomOf()).toBe("100%");
  const fit = screen.getByRole("button", { name: "Fit" });
  expect(fit.getAttribute("aria-pressed")).toBe("false");

  fireEvent.pointerDown(image, { ...pointer, clientX: 220, clientY: 190 });
  fireEvent.pointerMove(image, { ...pointer, clientX: 221, clientY: 191 });
  fireEvent.pointerUp(image, { ...pointer, clientX: 221, clientY: 191 });
  fireEvent.click(image);
  expect(fit.getAttribute("aria-pressed")).toBe("true");
});

test("+ - and 0 zoom and fit while the stage has focus, but not inside a field", () => {
  const { stage, image } = loaded();
  const start = zoomOf();
  fireEvent.keyDown(stage, { key: "+" });
  expect(zoomOf()).not.toBe(start);
  const zoomed = Number.parseInt(zoomOf()!, 10);
  expect(zoomed).toBeGreaterThan(Number.parseInt(start!, 10));
  fireEvent.keyDown(stage, { key: "-" });
  fireEvent.keyDown(stage, { key: "-" });
  expect(Number.parseInt(zoomOf()!, 10)).toBeLessThan(zoomed);
  fireEvent.keyDown(stage, { key: "0" });
  expect(
    screen.getByRole("button", { name: "Fit" }).getAttribute("aria-pressed"),
  ).toBe("true");
  expect(zoomOf()).toBe(start);
  // ⌘+ stays the app's zoom.
  fireEvent.keyDown(stage, { key: "+", metaKey: true });
  expect(zoomOf()).toBe(start);
  expect(image.style.width).not.toBe("");
});
