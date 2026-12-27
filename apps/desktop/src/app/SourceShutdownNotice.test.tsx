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
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { useStatusLine } from "@/components/ui/use-status-line";
import { SourceShutdownNotice } from "./SourceShutdownNotice";

afterEach(() => {
  cleanup();
  clearMocks();
});

function UndoExample() {
  const line = useStatusLine();
  return (
    <button
      onClick={() => line.show({ message: "Archived task", undo: () => {} })}
    >
      Archive
    </button>
  );
}

test("distinct notices with identical diagnostics wait for Undo and leave open Details in place", async () => {
  mockIPC(() => {}, { shouldMockEvents: true });
  await act(async () => {
    render(
      <StatusLineRegion>
        <UndoExample />
        <SourceShutdownNotice />
      </StatusLineRegion>,
    );
  });
  const event = "source-extension-shutdown-unconfirmed";
  const message = "host could not confirm exit";
  const first = { id: 1, message };
  const second = { id: 2, message };
  fireEvent.click(screen.getByRole("button", { name: "Archive" }));
  const undo = screen.getByRole("button", { name: "Undo" });
  act(() => undo.focus());
  await act(() => emit(event, first));
  expect(document.activeElement).toBe(undo);
  expect(screen.queryByRole("alert")).toBeNull();
  fireEvent.keyDown(undo, { key: "Escape" });
  const warning = await screen.findByRole("alert");
  fireEvent.click(within(warning).getByRole("button", { name: "Details" }));
  const copy = await screen.findByRole("button", { name: "Copy details" });
  act(() => copy.focus());
  await act(async () => {
    await emit(event, second);
    await emit(event, first);
    await emit(event, second);
  });
  expect(document.activeElement).toBe(copy);
  expect(screen.getByText(message)).toBeTruthy();
  fireEvent.keyDown(copy, { key: "Escape" });
  fireEvent.click(within(warning).getByRole("button", { name: "Dismiss" }));
  const next = await screen.findByRole("alert");
  fireEvent.click(within(next).getByRole("button", { name: "Details" }));
  expect(await screen.findByText(message)).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("button", { name: "Copy details" }), {
    key: "Escape",
  });
  fireEvent.click(within(next).getByRole("button", { name: "Dismiss" }));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  await act(async () => {
    await emit(event, first);
    await emit(event, second);
  });
  expect(screen.queryByRole("alert")).toBeNull();
});

test("a shutdown warning advises restarting and keeps the diagnostic behind Details", async () => {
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
  await act(() => emit(event, { id: 1, message: raw }));
  const warning = screen.getByRole("alert");
  expect(warning.textContent).not.toContain("update");
  expect(warning.textContent).toContain(
    "The source program may still be running.",
  );
  expect(warning.textContent).toContain("Quit and restart ticketd.");
  expect(warning.textContent).not.toContain(raw);
  expect(within(warning).queryByRole("button", { name: "Retry" })).toBeNull();
  fireEvent.click(within(warning).getByRole("button", { name: "Details" }));
  expect(screen.getByText(raw)).toBeTruthy();
});
