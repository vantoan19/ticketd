import { emitTo, listen } from "@tauri-apps/api/event";
import { afterEach, expect, test, vi } from "vitest";
import { onSourceExtensionShutdownUnconfirmed } from "./sources";

vi.mock("@tauri-apps/api/event", () => ({
  emitTo: vi.fn(),
  listen: vi.fn(),
}));

afterEach(() => vi.unstubAllGlobals());

test("requests retained shutdown notices after its event listener is active", async () => {
  const event = "source-extension-shutdown-unconfirmed";
  const message = "the first source program may still be running";
  const handler = vi.fn();
  const unlisten = vi.fn();
  const registered = Promise.withResolvers<() => void>();
  vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
  vi.mocked(listen).mockReturnValueOnce(registered.promise);
  vi.mocked(emitTo).mockImplementationOnce(async () => {
    const [registeredEvent, receive] = vi.mocked(listen).mock.calls[0];
    expect(registeredEvent).toBe(event);
    receive({ event, id: 1, payload: message });
  });

  const subscribed = onSourceExtensionShutdownUnconfirmed(handler);
  expect(emitTo).not.toHaveBeenCalled();
  registered.resolve(unlisten);

  expect(await subscribed).toBe(unlisten);
  expect(emitTo).toHaveBeenCalledWith(
    { kind: "App" },
    "source-extension-shutdown-listening",
  );
  expect(handler).toHaveBeenCalledExactlyOnceWith(message);
});
