// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { DriveAccessRecovery } from "./DriveAccessRecovery";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});
const reference = {
  connection_id: "opaque-account",
  metadata: {
    id: "file",
    name: "Last-known plan",
    mime_type: "text/plain",
    size_bytes: 4,
    web_url: "https://drive.google.com/file/d/file/view",
    resource_key: null,
  },
};

test("per-file authorization uses recovery Picker and refreshes without replacing the reference", async () => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "drive_configuration")
      return { configured: true, message: "Ready" };
    if (command === "check_drive_reference")
      return {
        reference,
        failure: {
          kind: "select_file",
          message: "Select the original file in Picker",
        },
      };
    if (command === "recover_drive_reference")
      return { reference, failure: null };
    throw new Error(`Unexpected command ${command}`);
  });
  const refreshed = vi.fn();
  render(
    <DriveAccessRecovery
      id="attachment"
      onRefresh={refreshed}
      renderContent={(name) => <p>Preview of {name}</p>}
    />,
  );
  expect(screen.queryByText("Preview of Last-known plan")).toBeNull();
  fireEvent.click(
    await screen.findByRole("button", { name: "Choose in Google Drive…" }),
  );
  await screen.findByText("Preview of Last-known plan");
  expect(screen.queryByText(/Open the latest version/)).toBeNull();
  expect(screen.getByRole("button", { name: "Refresh details" })).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("recover_drive_reference", {
    id: "attachment",
    operationId: expect.any(String),
  });
  expect(refreshed).toHaveBeenCalledOnce();
  expect(invoke).not.toHaveBeenCalledWith(
    "select_drive_files",
    expect.anything(),
  );
});

test("offline retry and denied guidance preserve uncertainty and use no automatic byte download", async () => {
  let kind = "offline";
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "open_attachment") return;
    if (command === "drive_configuration")
      return { configured: true, message: "Ready" };
    if (command === "check_drive_reference")
      return {
        reference,
        failure: { kind, message: "Last-known details are retained" },
      };
    throw new Error(`Unexpected command ${command}`);
  });
  render(<DriveAccessRecovery id="attachment" onRefresh={() => {}} />);
  await screen.findByText("Google Drive is unavailable");
  kind = "inaccessible_or_missing";
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await screen.findByText("Access or availability is uncertain");
  expect(screen.getByText(/request access from its owner/)).toBeTruthy();
  kind = "permission_denied";
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await screen.findByText("Drive permission denied");
  expect(invoke).not.toHaveBeenCalledWith("open_attachment", expect.anything());
  fireEvent.click(
    screen.getByRole("button", { name: "Request access in Drive" }),
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("open_attachment", {
      id: "attachment",
    }),
  );
});

test("unmount cancels an active recovery and ignores its late completion", async () => {
  let finish: ((value: unknown) => void) | undefined;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "drive_configuration")
      return { configured: true, message: "Ready" };
    if (command === "check_drive_reference")
      return {
        reference,
        failure: { kind: "reauthorize", message: "Reconnect" },
      };
    if (command === "recover_drive_reference")
      return new Promise((resolve) => {
        finish = resolve;
      });
    if (command === "cancel_drive_selection") return;
    throw new Error(`Unexpected command ${command}`);
  });
  const refreshed = vi.fn();
  const view = render(
    <DriveAccessRecovery id="attachment" onRefresh={refreshed} />,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Reconnect" }));
  await screen.findByRole("button", { name: "Cancel selection" });
  view.unmount();
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("cancel_drive_selection", {
      operationId: expect.any(String),
    }),
  );
  finish?.({ reference, failure: null });
  expect(refreshed).not.toHaveBeenCalled();
});

test("an older initial check cannot overwrite a successful explicit retry", async () => {
  let finishInitial: ((value: unknown) => void) | undefined;
  let checks = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "drive_configuration")
      return { configured: true, message: "Ready" };
    if (command === "check_drive_reference") {
      if (++checks === 1)
        return new Promise((resolve) => {
          finishInitial = resolve;
        });
      return { reference, failure: null };
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(<DriveAccessRecovery id="attachment" onRefresh={() => {}} />);
  await waitFor(() => expect(checks).toBe(1));
  fireEvent.click(screen.getByRole("button", { name: "Refresh details" }));
  await screen.findByText("Current source in Google Drive");
  await act(async () =>
    finishInitial?.({
      reference,
      failure: { kind: "offline", message: "Old offline observation" },
    }),
  );
  expect(screen.getByText("Current source in Google Drive")).toBeTruthy();
  expect(screen.queryByText("Old offline observation")).toBeNull();
});
