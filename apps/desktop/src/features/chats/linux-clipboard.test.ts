// @vitest-environment jsdom
import { afterEach, expect, test, vi } from "vitest";
import {
  linuxClipboardPickerType,
  readLinuxClipboardImage,
  redactedLinuxPaste,
} from "./linux-clipboard";

const grant = "1b2eac868ebf49a3a96ba0697e00bc2e";

afterEach(() => vi.unstubAllGlobals());

test("the Linux image fallback is limited to an empty DOM clipboard", () => {
  const payload = (types: string[], items = 0, files = 0, text = "") =>
    ({
      types,
      items: { length: items },
      files: { length: files },
      getData: (format: string) => (format === "text/plain" ? text : ""),
    }) as unknown as DataTransfer;
  expect(redactedLinuxPaste(payload([]))).toBe(true);
  expect(redactedLinuxPaste(payload(["text/plain"]))).toBe(false);
  expect(redactedLinuxPaste(payload(["text/uri-list"]))).toBe(false);
  expect(redactedLinuxPaste(payload([], 1))).toBe(false);
  expect(redactedLinuxPaste(payload([], 0, 1))).toBe(false);
  expect(redactedLinuxPaste(payload([], 0, 0, "/work/notes.txt"))).toBe(false);
});

test("the Linux clipboard fallback does not open a chooser without its native grant", async () => {
  const picker = document.createElement("input");
  picker.showPicker = vi.fn();
  expect(linuxClipboardPickerType()).toBeUndefined();
  await expect(readLinuxClipboardImage(picker)).resolves.toBeNull();
  expect(picker.showPicker).not.toHaveBeenCalled();
});

test("the Linux chooser's reply reaches only the paste that requested it", async () => {
  const picker = document.createElement("input");
  vi.stubGlobal("__TICKETD_LINUX_CLIPBOARD__", grant);
  let id = "";
  const deliver = (id: string, name: string) =>
    window.dispatchEvent(
      new CustomEvent("ticketd-clipboard-image", {
        detail: {
          id,
          attachment: { name, dataUrl: "data:image/png;base64,YWJj" },
        },
      }),
    );
  picker.showPicker = vi.fn(() => {
    id = picker.accept.replace(
      `application/x-ticketd-clipboard-${grant}-image-`,
      "",
    );
    deliver("past-request", "wrong.png");
    deliver(id, "Screenshot.png");
  });
  await expect(readLinuxClipboardImage(picker)).resolves.toEqual({
    name: "Screenshot.png",
    dataUrl: "data:image/png;base64,YWJj",
  });
  expect(id).toMatch(/^[0-9a-f-]{36}$/);
  expect(picker.showPicker).toHaveBeenCalledOnce();
});
