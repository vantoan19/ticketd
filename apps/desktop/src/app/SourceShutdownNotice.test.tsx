// @vitest-environment jsdom
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { SourceShutdownNotice } from "./SourceShutdownNotice";

afterEach(() => {
  cleanup();
  clearMocks();
});

test("a scheduled shutdown warning advises restarting and keeps the diagnostic behind Details", async () => {
  mockIPC(() => {}, { shouldMockEvents: true });
  await act(async () => {
    render(
      <StatusLineRegion>
        <SourceShutdownNotice />
      </StatusLineRegion>,
    );
  });

  const event = "source-extension-shutdown-unconfirmed";
  await act(() => emit(event, { message: "unexpected shape" }));
  expect(screen.queryByRole("alert")).toBeNull();

  const raw = "RAW-SCHEDULED-SHUTDOWN";
  await act(() => emit(event, raw));
  const warning = screen.getByRole("alert");
  expect(warning.textContent).toContain(
    "An update from the old source program was skipped.",
  );
  expect(warning.textContent).toContain(
    "The old program may still be running.",
  );
  expect(warning.textContent).toContain("Quit and restart ticketd.");
  expect(warning.textContent).not.toContain(raw);
  expect(within(warning).queryByRole("button", { name: "Retry" })).toBeNull();
  fireEvent.click(within(warning).getByRole("button", { name: "Details" }));
  expect(screen.getByText(raw)).toBeTruthy();
});
