// @vitest-environment jsdom
import { cleanup, renderHook } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createElement, type ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { updateClient, type UpdateInfo, type UpdateSnapshot } from "./client";
import { UpdatesContext, useUpdateNotice } from "./update-state";

afterEach(() => {
  cleanup();
  clearMocks();
  vi.clearAllMocks();
});

const sampleUpdate: UpdateInfo = {
  version: "0.3.0",
  release_url: "https://github.com/vantoan19/ticketd/releases/tag/v0.3.0",
  upgrades_workspace: false,
};

const baseSnapshot = {
  revision: 1,
  automatic: true,
  dismissed: false,
  install_on_quit: true,
};

function renderNotice(initial: UpdateSnapshot) {
  let snapshot = initial;
  const dismiss = vi.fn(async () => {});
  const wrapper = ({ children }: { children: ReactNode }) =>
    createElement(
      UpdatesContext,
      {
        value: {
          snapshot,
          setAutomatic: async () => {},
          openRestart: vi.fn(),
          dismiss,
        },
      },
      children,
    );
  const hook = renderHook(() => useUpdateNotice(), { wrapper });
  return {
    ...hook,
    dismiss,
    setSnapshot(next: UpdateSnapshot) {
      snapshot = next;
      hook.rerender();
    },
  };
}

it("validates downloading percent bounds and restart install phases from the bridge", async () => {
  let payload: unknown = {
    ...baseSnapshot,
    status: "downloading",
    update: sampleUpdate,
    percent: 42,
    manual: true,
  };
  mockIPC((command) => {
    if (command === "updates_state") return payload;
    throw new Error(`Unexpected command ${command}`);
  });

  expect(await updateClient.state()).toEqual({
    ...baseSnapshot,
    status: "downloading",
    update: sampleUpdate,
    percent: 42,
    manual: true,
  });

  payload = {
    ...baseSnapshot,
    revision: 2,
    status: "downloading",
    update: sampleUpdate,
    percent: null,
    manual: false,
  };
  expect(await updateClient.state()).toEqual({
    ...baseSnapshot,
    revision: 2,
    status: "downloading",
    update: sampleUpdate,
    percent: null,
    manual: false,
  });

  for (const status of ["closing_chats", "installing"] as const) {
    payload = { ...baseSnapshot, revision: 3, status, update: sampleUpdate };
    expect(await updateClient.state()).toEqual({
      ...baseSnapshot,
      revision: 3,
      status,
      update: sampleUpdate,
    });
  }

  for (const badPercent of [-1, 101, 42.5]) {
    payload = {
      ...baseSnapshot,
      status: "downloading",
      update: sampleUpdate,
      percent: badPercent,
      manual: true,
    };
    await expect(updateClient.state()).rejects.toThrow();
  }
});

it("stays quiet during background auto-downloads and appears once Ready", () => {
  const { result, setSnapshot } = renderNotice({
    ...baseSnapshot,
    status: "downloading",
    update: sampleUpdate,
    percent: 35,
    manual: false,
  } as UpdateSnapshot);

  expect(result.current).toBeUndefined();

  setSnapshot({
    ...baseSnapshot,
    revision: 2,
    status: "ready",
    update: sampleUpdate,
  });

  expect(result.current?.title).toBe("Update ready");
  expect(result.current?.reference).toBe("v0.3.0");
  expect(result.current?.primaryAction?.label).toBe("Restart");
});

it("shows download progress for manual checks and reappears if Ready replaces a dismissed download", () => {
  const { result, setSnapshot, dismiss } = renderNotice({
    ...baseSnapshot,
    status: "downloading",
    update: sampleUpdate,
    percent: 64,
    manual: true,
  } as UpdateSnapshot);

  expect(result.current).toMatchObject({
    tone: "neutral",
    title: "Downloading update",
    reference: "v0.3.0",
    progress: 64,
  });

  result.current?.onDismiss();
  expect(dismiss).toHaveBeenCalledWith("0.3.0");

  setSnapshot({
    ...baseSnapshot,
    revision: 2,
    dismissed: true,
    status: "downloading",
    update: sampleUpdate,
    percent: 90,
    manual: true,
  } as UpdateSnapshot);
  expect(result.current).toBeUndefined();

  // When the verified update becomes ready (backend clears download dismissal),
  // the ready prompt reappears.
  setSnapshot({
    ...baseSnapshot,
    revision: 3,
    dismissed: false,
    status: "ready",
    update: sampleUpdate,
  });
  expect(result.current?.title).toBe("Update ready");
  expect(result.current?.primaryAction?.label).toBe("Restart");
});

it("passes indeterminate null progress for manual downloads without content length and hides during install phases", () => {
  const { result, setSnapshot } = renderNotice({
    ...baseSnapshot,
    status: "downloading",
    update: sampleUpdate,
    percent: null,
    manual: true,
  } as UpdateSnapshot);

  expect(result.current).toMatchObject({
    title: "Downloading update",
    progress: null,
  });

  for (const status of ["closing_chats", "installing"] as const) {
    setSnapshot({
      ...baseSnapshot,
      revision: 2,
      status,
      update: sampleUpdate,
    } as UpdateSnapshot);
    expect(result.current).toBeUndefined();
  }
});
