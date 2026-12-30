// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeAll, expect, it, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import type { UpdateInfo } from "./client";
import { UpdatesProvider } from "./UpdatesProvider";
import { useUpdates } from "./update-state";

beforeAll(async () => {
  await preloadAllLazyViews();
});

afterEach(() => {
  cleanup();
  clearMocks();
  vi.restoreAllMocks();
});

const sampleUpdate: UpdateInfo = {
  version: "0.3.0",
  release_url: "https://github.com/vantoan19/ticketd/releases/tag/v0.3.0",
  upgrades_workspace: false,
};

function OpenRestartTrigger() {
  const updates = useUpdates();
  return (
    <button type="button" onClick={() => updates?.openRestart(sampleUpdate)}>
      Open restart dialog
    </button>
  );
}

function setup({
  platform = "MacIntel",
  beforeInstall = vi.fn(async () => {}),
  onInstall,
}: {
  platform?: string;
  beforeInstall?: () => Promise<void>;
  onInstall?: () => Promise<void>;
} = {}) {
  vi.spyOn(navigator, "platform", "get").mockReturnValue(platform);
  const install = vi.fn(onInstall ?? (() => new Promise<void>(() => {})));
  mockIPC(
    (command) => {
      if (command === "updates_state") {
        return {
          revision: 1,
          automatic: true,
          dismissed: false,
          install_on_quit: platform === "MacIntel" || platform === "Win32",
          status: "ready",
          update: sampleUpdate,
        };
      }
      if (command === "updates_restart_details") {
        return { chats: 1, runs: 0 };
      }
      if (command === "updates_install") {
        return install();
      }
    },
    { shouldMockEvents: true },
  );

  render(
    <UpdatesProvider beforeInstall={beforeInstall}>
      <OpenRestartTrigger />
    </UpdatesProvider>,
  );

  fireEvent.click(screen.getByRole("button", { name: "Open restart dialog" }));
  return { install, beforeInstall };
}

it("shows live Closing Chats then Installing phases across platforms", async () => {
  const { beforeInstall, install } = setup({ platform: "Linux x86_64" });
  const dialog = within(
    screen.getByRole("dialog", { name: "Restart to update to ticketd 0.3.0?" }),
  );
  expect(
    dialog.getByText(
      "ticketd closes and opens again. Your workspace, drafts and settings stay as they are.",
    ),
  ).toBeTruthy();
  expect(await dialog.findByText("1 Chat is going")).toBeTruthy();

  const restart = dialog.getByRole("button", { name: "Restart now" });
  await waitFor(() => expect(restart.hasAttribute("disabled")).toBe(false));
  fireEvent.click(restart);

  await waitFor(() => expect(beforeInstall).toHaveBeenCalledTimes(1));
  await waitFor(() => expect(install).toHaveBeenCalledTimes(1));

  await act(async () => {
    await emit("ticketd://update-state", {
      revision: 2,
      automatic: true,
      dismissed: false,
      install_on_quit: false,
      status: "closing_chats",
      update: sampleUpdate,
    });
  });

  expect(dialog.getByRole("button", { name: "Closing Chats…" })).toBeTruthy();
  expect(
    dialog.getByRole("button", { name: "Not now" }).hasAttribute("disabled"),
  ).toBe(true);

  await act(async () => {
    await emit("ticketd://update-state", {
      revision: 3,
      automatic: true,
      dismissed: false,
      install_on_quit: false,
      status: "installing",
      update: sampleUpdate,
    });
  });

  expect(dialog.getByRole("button", { name: "Installing…" })).toBeTruthy();
});

it("tells Windows users before closing that ticketd will install and reopen by itself", async () => {
  setup({ platform: "Win32" });
  const dialog = within(
    screen.getByRole("dialog", { name: "Restart to update to ticketd 0.3.0?" }),
  );
  expect(
    dialog.getByText(/closes, runs the installer, and reopens by itself/i),
  ).toBeTruthy();

  const restart = dialog.getByRole("button", { name: "Restart now" });
  await waitFor(() => expect(restart.hasAttribute("disabled")).toBe(false));
  fireEvent.click(restart);

  await act(async () => {
    await emit("ticketd://update-state", {
      revision: 2,
      automatic: true,
      dismissed: false,
      install_on_quit: true,
      status: "closing_chats",
      update: sampleUpdate,
    });
  });
  expect(dialog.getByRole("button", { name: "Closing Chats…" })).toBeTruthy();

  await act(async () => {
    await emit("ticketd://update-state", {
      revision: 3,
      automatic: true,
      dismissed: false,
      install_on_quit: true,
      status: "installing",
      update: sampleUpdate,
    });
  });
  expect(dialog.getByRole("button", { name: "Installing…" })).toBeTruthy();
  expect(dialog.getByText(/reopen by itself/i)).toBeTruthy();
});

it("recovers cleanly if installing fails so the user can retry", async () => {
  let attempt = 0;
  setup({
    platform: "MacIntel",
    onInstall: async () => {
      attempt += 1;
      if (attempt === 1) {
        await emit("ticketd://update-state", {
          revision: 2,
          automatic: true,
          dismissed: false,
          install_on_quit: true,
          status: "closing_chats",
          update: sampleUpdate,
        });
        await emit("ticketd://update-state", {
          revision: 3,
          automatic: true,
          dismissed: false,
          install_on_quit: true,
          status: "ready",
          update: sampleUpdate,
        });
        throw new Error("installer cancelled");
      }
    },
  });

  const dialog = within(
    screen.getByRole("dialog", { name: "Restart to update to ticketd 0.3.0?" }),
  );
  const restart = dialog.getByRole("button", { name: "Restart now" });
  await waitFor(() => expect(restart.hasAttribute("disabled")).toBe(false));
  fireEvent.click(restart);

  expect(await dialog.findByRole("alert")).toBeTruthy();
  expect(dialog.getByRole("button", { name: "Restart now" })).toBeTruthy();
  expect(
    dialog.getByRole("button", { name: "Not now" }).hasAttribute("disabled"),
  ).toBe(false);
});
