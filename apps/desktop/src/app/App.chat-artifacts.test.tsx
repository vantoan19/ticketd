// @vitest-environment jsdom
import { vi } from "vitest";

vi.mock(
  "@/lib/feature-availability",
  async () => (await import("./app-test-mocks")).graphAvailability,
);
vi.mock(
  "@tauri-apps/api/core",
  async () => (await import("./app-test-mocks")).tauriCoreMock,
);
vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  onSyncStatus: (await import("./app-test-mocks")).onSyncStatusMock,
}));
vi.mock("@/features/tickets/DependencyGraph", () => ({ default: () => null }));
vi.mock(
  "@/components/layout/launch",
  async () => (await import("./app-test-mocks")).launchMock,
);
vi.mock(
  "@uiw/react-codemirror",
  async () => (await import("./app-test-mocks")).codeMirrorMock,
);

import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { expect, test } from "vitest";
import { App } from "@/app/App";
import { artifactView } from "@/features/artifacts/organize/test-fixtures";
import { bridgeDefault } from "@/test/bridge-defaults";
import { altBack, bridge, setupAppTestLifecycle } from "./app-test-harness";

setupAppTestLifecycle();

const card = {
  artifact_id: artifactView.id,
  version_id: "version-2",
  title: artifactView.title,
  artifact_type: "file",
  number: 2,
  current_version_id: "version-3",
  released: false,
  incomplete: false,
  primary: "notes.txt",
  primary_filename: "notes.txt",
  thumbnail: null,
};

const version = (id: string, number: number, extra: object = {}) => ({
  id,
  number,
  current: false,
  saved_at: "2026-12-18T10:00:00Z",
  saved_by: "Designer",
  device: null,
  note: null,
  restored_from: null,
  approvals: [],
  removed: false,
  contender: false,
  shared_base: false,
  draft_base: null,
  passed_over: [],
  ...extra,
});

const view = {
  ...artifactView,
  artifact_type: "file" as const,
  archived: false,
  version_id: "version-2",
  number: 2,
  current_version_id: "version-3",
  current_number: 3,
  next_number: 4,
};

/** A Chat that saved v2 of an Artifact and then changed a file in its folder. */
async function openChat() {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const chats = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "chat-art", title: "Checkout review" }),
        items: [
          {
            kind: "files",
            id: "changed",
            at: "2026-12-18T10:00:00Z",
            turn_id: "turn-1",
            state: "ended",
            files: [
              {
                path: "checkout.html",
                open_path: "/tmp/mori/checkout.html",
                kind: "added",
                confirmed: true,
              },
            ],
          },
        ],
      },
    ],
  });
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "chat_artifacts")
        return [{ turn_id: "turn-1", saved_at: "2026-12-18T10:00:00Z", card }];
      if (command === "artifact_open") return view;
      if (command === "artifact_versions")
        return [
          version("version-3", 3, { current: true }),
          version("version-2", 2),
          version("draft-1", 3, { draft_base: 2 }),
        ];
      if (command === "artifact_save_options")
        return {
          filename: "checkout.html",
          suggested_type: "file",
          links: [],
          owner: null,
          continuations: [
            {
              artifact_id: view.id,
              title: view.title,
              artifact_type: "file",
              current_version_id: "version-2",
            },
          ],
        };
      if (command === "add_artifact_version")
        return { status: "conflict", view, draft_version_id: "draft-1" };
      return bridgeDefault(command, args);
    },
  );
  render(
    <ChatClientContext value={chats}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Chats/ }));
  fireEvent.click(
    await screen.findByRole("button", { name: /^Checkout review/ }),
  );
  const details = await screen.findByRole("button", { name: "Details" });
  if (details.getAttribute("aria-pressed") !== "true") fireEvent.click(details);
}

test("Expand from an Artifact tab and back keeps the Chat's draft and scroll position", async () => {
  await openChat();
  const composer = await screen.findByPlaceholderText(/^Message /);
  fireEvent.change(composer, { target: { value: "half written" } });
  // jsdom has no layout: the same transcript element, never remade, is what
  // keeps its scroll position.
  const transcript = document.querySelector(".chat-scroll");
  fireEvent.click(
    await screen.findByRole("button", {
      name: new RegExp(`^${view.title}\\s*v2$`),
    }),
  );
  fireEvent.keyDown(await screen.findByRole("button", { name: "Version 2" }), {
    key: "Enter",
  });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Open in Artifacts" }),
  );
  await waitFor(() =>
    expect(document.querySelector(".artifacts-page")).not.toBeNull(),
  );

  fireEvent.keyDown(document.body, altBack);

  expect(
    await screen.findByRole("heading", { name: "Checkout review" }),
  ).toBeTruthy();
  expect(document.querySelector(".chat-scroll")).toBe(transcript);
  expect(screen.getByPlaceholderText(/^Message /)).toBe(composer);
  expect((composer as HTMLTextAreaElement).value).toBe("half written");
});

test("a stale save of a Chat's file asks which version to keep", async () => {
  await openChat();
  const files = await screen.findByRole("region", { name: "Files" });
  fireEvent.contextMenu(within(files).getByText("checkout.html"));
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /Save as Artifact/ }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: `New version of ${view.title}` }),
  );
  expect(
    await screen.findByRole("dialog", {
      name: "A newer version is available",
    }),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Keep draft" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Review v3" })).toBeTruthy();
});
