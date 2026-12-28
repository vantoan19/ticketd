import { emitTo, listen } from "@tauri-apps/api/event";
import { afterEach, expect, test, vi } from "vitest";
import { deferred } from "@/lib/workspace-reads/test-support";
import { bridgeDefault } from "@/test/bridge-defaults";
import {
  onExtensionRequest,
  onSourceExtensionShutdownUnconfirmed,
} from "./sources";

vi.mock("@tauri-apps/api/event", () => ({
  emitTo: vi.fn(),
  listen: vi.fn(),
}));

afterEach(() => vi.unstubAllGlobals());

test("requests retained shutdown notices after its event listener is active", async () => {
  const event = "source-extension-shutdown-unconfirmed";
  const notice = {
    id: 1,
    message: "the first source program may still be running",
  };
  const handler = vi.fn();
  const unlisten = vi.fn();
  const registered = deferred<() => void>();
  vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
  vi.mocked(listen).mockReturnValueOnce(registered.promise);
  vi.mocked(emitTo).mockImplementationOnce(async () => {
    const registration = vi.mocked(listen).mock.calls[0];
    expect(registration?.[0]).toBe(event);
    registration?.[1]({ event, id: 1, payload: notice });
  });

  const subscribed = onSourceExtensionShutdownUnconfirmed(handler);
  expect(emitTo).not.toHaveBeenCalled();
  registered.resolve(unlisten);

  expect(await subscribed).toBe(unlisten);
  expect(emitTo).toHaveBeenCalledWith(
    { kind: "App" },
    "source-extension-shutdown-listening",
  );
  expect(handler).toHaveBeenCalledExactlyOnceWith(notice);
});

test("a pending request read failure is reported and the next event recovers", async () => {
  const invoke = vi
    .fn(async (command: string) => bridgeDefault(command))
    .mockRejectedValueOnce(new Error("pending read failed"));
  vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
  vi.mocked(listen).mockResolvedValueOnce(() => {});
  const show = vi.fn();
  const failed = vi.fn();
  const dispose = await onExtensionRequest(show, failed);
  await vi.waitFor(() => expect(failed).toHaveBeenCalledOnce());
  expect(show).not.toHaveBeenCalled();
  const event = "source-extension-request";
  vi.mocked(listen).mock.calls.at(-1)?.[1]({ event, id: 2, payload: null });
  await vi.waitFor(() => expect(show).toHaveBeenCalledExactlyOnceWith(null));
  dispose();
});
