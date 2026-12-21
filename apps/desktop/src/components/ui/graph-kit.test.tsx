// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, expect, test } from "vitest";
import { GraphNodeCard, ZoomControls } from "./graph-kit";

afterEach(cleanup);

test("a canvas card names its visible status before the title", () => {
  render(<GraphNodeCard icon={null} meta="Done" title="Review notes" />);
  const card = screen.getByRole("button", { name: "Done Review notes" });
  expect(card.textContent?.trim().replace(/\s+/g, " ")).toBe(
    "Done Review notes",
  );
});

test("zoom reaches its limit without losing the keyboard position", async () => {
  function CanvasZoom() {
    const [zoom, setZoom] = useState(1);
    return (
      <ZoomControls
        zoom={zoom}
        max={1.2}
        onZoomOut={() => setZoom(zoom - 0.2)}
        onZoomIn={() => setZoom(zoom + 0.2)}
        onReset={() => setZoom(1)}
        onFit={() => setZoom(0.8)}
      />
    );
  }

  const user = userEvent.setup();
  render(<CanvasZoom />);
  const zoomIn = screen.getByRole("button", { name: "Zoom in" });
  zoomIn.focus();
  await user.keyboard("{Enter}");
  expect(zoomIn.getAttribute("aria-disabled")).toBe("true");
  expect(document.activeElement).toBe(zoomIn);
  await user.keyboard("{Enter}");
  screen.getByRole("button", { name: "Zoom 120%, zoom to 100%" });
  await user.tab();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Fit to view" }),
  );
  await user.keyboard("{Enter}");
  screen.getByRole("button", { name: "Zoom 80%, zoom to 100%" });
});
