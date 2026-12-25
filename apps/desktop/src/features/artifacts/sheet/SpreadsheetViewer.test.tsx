// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import type { Spreadsheet } from "@/lib/api/artifact-viewers";
import { TestReads } from "@/lib/workspace-reads/testing";
import type { ViewerPlace } from "../viewer-place";
import { SpreadsheetViewer } from "./SpreadsheetViewer";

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

const sheet = (name: string, rows: string[][]) => ({
  name,
  rows,
  truncated: false,
  drawings: false,
});

const file = {
  name: "Order totals.xlsx",
  filename: "Order totals.xlsx",
  role: "primary",
  primary: true,
  file_id: "file",
  size_bytes: 1,
  locator: "attachment:file",
  target: "file~revision",
  missing: null,
};

function open(content: Spreadsheet, entry?: ViewerPlace) {
  mockIPC((command) =>
    command === "artifact_spreadsheet" ? content : undefined,
  );
  const onPlace = vi.fn<(place: ViewerPlace) => void>();
  render(
    <SpreadsheetViewer
      artifactId="artifact"
      versionId="version"
      file={file}
      entry={entry}
      onPlace={onPlace}
    />,
    { wrapper: TestReads },
  );
  return onPlace;
}

const workbook: Spreadsheet = {
  kind: "workbook",
  sheets: [
    sheet("Orders", [
      ["Print", "Sales"],
      ["High tide", "$864"],
    ]),
    sheet("Costs", [["Paper"]]),
  ],
};

test("keys move and extend the selection, and each place is reported", async () => {
  const user = userEvent.setup();
  const onPlace = open(workbook);
  await user.click(await screen.findByRole("gridcell", { name: "B2, $864" }));
  await user.keyboard("{Shift>}{ArrowDown}{/Shift}");
  expect(onPlace).toHaveBeenLastCalledWith({
    kind: "range",
    sheet: "Orders",
    range: "B2:B3",
  });
  expect(document.activeElement).toBe(
    screen.getByRole("gridcell", { name: "B3" }),
  );
});

test("another sheet starts at its first cell", async () => {
  const user = userEvent.setup();
  const onPlace = open(workbook);
  await user.click(await screen.findByRole("tab", { name: "Costs" }));
  screen.getByRole("gridcell", { name: "A1, Paper" });
  expect(onPlace).toHaveBeenLastCalledWith({
    kind: "range",
    sheet: "Costs",
    range: "A1",
  });
});

test("an entry's missing sheet is named, not replaced silently", async () => {
  open(workbook, { kind: "range", sheet: "Returns", range: "A1" });
  expect((await screen.findByRole("status")).textContent).toContain(
    "This version has no sheet “Returns”. Showing the start.",
  );
});
