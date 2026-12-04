// @vitest-environment jsdom
import { afterEach, expect, test } from "vitest";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { attachments } from "./attachments";

afterEach(clearMocks);

test("a text response may arrive as an array of bytes from the fallback transport", async () => {
  mockIPC(() => Array.from(new TextEncoder().encode("hé\n")));
  expect(await attachments.text("workspace", "id")).toBe("hé\n");
});

test("a PDF response keeps bytes as they are and rejects an array that is not bytes", async () => {
  mockIPC(() => new Uint8Array([37, 80, 68, 70]).buffer);
  expect([...(await attachments.pdf("workspace", "id"))]).toEqual([
    37, 80, 68, 70,
  ]);
  for (const bad of [[37, 256], [37, -1], [37, 1.5], [37, "P"], {}, "text"]) {
    mockIPC(() => bad);
    await expect(attachments.pdf("workspace", "id")).rejects.toThrow(
      "did not arrive as bytes",
    );
  }
});

test("an HTML preview session requires a decodable start page", async () => {
  const origin = "http://127.0.0.1:43000";
  const token = "a".repeat(64);
  const session = {
    origin,
    token,
    nonce: "b".repeat(64),
    linkNonce: "c".repeat(64),
    url: `${origin}/p/${token}/chapters/caf%C3%A9%20%25.html`,
    pages: ["chapters/café %.html"],
  };
  let url = session.url;
  mockIPC(() => ({ ...session, url }));
  await expect(attachments.openHtmlPreview("workspace", "id")).resolves.toEqual(
    session,
  );

  url = `${origin}/p/${token}/chapters/%FF.html`;
  await expect(attachments.openHtmlPreview("workspace", "id")).rejects.toThrow(
    "Invalid HTML preview session URL",
  );
});

test("a file over the upload limit is refused with a way forward the app offers", async () => {
  mockIPC(() => 1024);
  const file = new File([new Uint8Array(2048)], "big.png");
  const refusal = await attachments
    .upload(file, "request-1", () => {})
    .catch((reason: unknown) => reason);
  expect(refusal).toBeInstanceOf(Error);
  const message = (refusal as Error).message;
  expect(message).toContain("upload limit");
  // Settings › Files has no limit control, so it cannot be the advice.
  expect(message).not.toContain("Settings");
  expect(message).toContain("smaller file");
});
