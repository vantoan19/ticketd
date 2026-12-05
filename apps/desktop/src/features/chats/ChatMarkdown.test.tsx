// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatMarkdown } from "./ChatMarkdown";
import { ChatClientContext, type ChatClient } from "./client";
import { createMockChatClient } from "./mock-client";

afterEach(cleanup);

test("Chat Markdown only draws an image accepted by the scoped host, with plain path fallback", async () => {
  const image = "data:image/png;base64,aW1hZ2U=";
  const readLocalImage = vi
    .fn<ChatClient["readLocalImage"]>()
    .mockImplementation(async (_chat, path) => {
      if (path === "art/results chart.png") return image;
      throw new Error("Not a Chat-folder image");
    });
  const open = vi.fn();
  render(
    <ChatClientContext value={{ ...createMockChatClient(), readLocalImage }}>
      <ChatMarkdown
        chatId="c1"
        folder="/work/project"
        source={[
          "![Results](<art/results chart.png>)",
          "![Private](../private.png)",
          "![Remote](https://example.test/remote.png)",
          "![Active](data:image/svg+xml;base64,PHN2Zz4=)",
        ].join("\n\n")}
        onOpen={open}
      />
    </ChatClientContext>,
  );
  const shown = await screen.findByRole("img", { name: "Results" });
  expect(shown.getAttribute("src")).toBe(image);
  expect(screen.getByText("../private.png")).toBeTruthy();
  expect(screen.getByText("https://example.test/remote.png")).toBeTruthy();
  expect(screen.getByText("data:image/svg+xml;base64,PHN2Zz4=")).toBeTruthy();
  expect(screen.getAllByRole("img")).toEqual([shown]);
  expect(readLocalImage.mock.calls).toEqual([
    ["c1", "art/results chart.png"],
    ["c1", "../private.png"],
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Open Results" }));
  expect(open).toHaveBeenCalledExactlyOnceWith(
    {
      kind: "image",
      path: "art/results chart.png",
      src: image,
      title: "results chart.png",
    },
    expect.any(HTMLElement),
  );
});
