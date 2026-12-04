// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { ChatFileTabs } from "./ChatFileTabs";
import { createChatFileTabs } from "./chat-file-tabs";

afterEach(cleanup);

test("the file tab bar appears around the conversation only while files are open", () => {
  const store = createChatFileTabs().forChat("c1");
  render(
    <ChatFileTabs
      chatId="c1"
      conversation="Main Chat"
      store={store}
      onReturn={() => {}}
    >
      <p>Transcript</p>
    </ChatFileTabs>,
  );
  expect(screen.queryByRole("tablist")).toBeNull();
  act(() =>
    store.open({
      kind: "output",
      id: "tool1",
      title: "Build output",
      output: { command: "npm run build", text: "Build finished.", wrap: true },
    }),
  );
  expect(
    screen.getByRole("tab", { name: "Build output", selected: true }),
  ).toBeTruthy();
  expect(
    screen.getByRole("region", { name: "Output of npm run build" }).textContent,
  ).toContain("Build finished.");
  expect(screen.getByText("Transcript").closest("[inert]")).toBeTruthy();
  fireEvent.mouseDown(screen.getByRole("tab", { name: "Main Chat" }), {
    button: 0,
  });
  expect(screen.getByText("Transcript").closest("[inert]")).toBeNull();
  fireEvent.keyDown(screen.getByRole("tab", { name: "Build output" }), {
    key: "Delete",
  });
  expect(screen.queryByRole("tablist")).toBeNull();
  expect(screen.getByText("Transcript")).toBeTruthy();
});
