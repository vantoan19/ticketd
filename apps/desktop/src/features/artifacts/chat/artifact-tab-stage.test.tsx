// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { NO_ATTACHMENTS } from "@/features/chats/composer-attachments";
import { ComposerDraft } from "@/features/chats/drafts";
import { TestReads } from "@/lib/workspace-reads/testing";
import { artifactView } from "../organize/test-fixtures";
import { ArtifactPageNavigation } from "./artifact-open";
import { BesideChatContext, useBesideDesign } from "../design/comments/beside";
import { ArtifactTabStage } from "./ArtifactTabStage";

afterEach(() => {
  cleanup();
  clearMocks();
});

test("Expand opens the page at the tab's Artifact and version, out of the library's way", async () => {
  mockIPC((command) => {
    if (command === "artifact_open")
      return { ...artifactView, artifact_type: "file", files: [] };
    if (command === "artifact_versions") return [];
    return null;
  });
  const page = vi.fn();
  render(
    <TestReads>
      <ArtifactPageNavigation value={page}>
        <ArtifactTabStage
          id={artifactView.id}
          version={artifactView.version_id}
          active
          onVersion={() => {}}
        />
      </ArtifactPageNavigation>
    </TestReads>,
  );
  await userEvent.click(
    await screen.findByRole("button", { name: /^Version / }),
  );
  await userEvent.click(
    await screen.findByRole("menuitem", { name: "Open in Artifacts" }),
  );
  expect(page).toHaveBeenCalledWith({
    id: artifactView.id,
    version: artifactView.version_id,
    entry: undefined,
    expanded: true,
  });
});

const savedVersion = {
  id: "version-1",
  number: 1,
  current: false,
  saved_at: "2026-12-18T10:00:00Z",
  saved_by: null,
  device: null,
  note: null,
  restored_from: null,
  approvals: [],
  removed: false,
  contender: false,
  shared_base: false,
  draft_base: null,
  passed_over: [],
};

test("Two waiting handoffs are said in the tab, and their shared start opens as that version", async () => {
  mockIPC((command) => {
    if (command === "artifact_open")
      return {
        ...artifactView,
        artifact_type: "file",
        files: [],
        unresolved: true,
        version_id: "version-2a",
        number: 2,
      };
    if (command === "artifact_versions")
      return [
        { ...savedVersion, id: "version-2a", number: 2, contender: true },
        { ...savedVersion, id: "version-2b", number: 2, contender: true },
        { ...savedVersion, shared_base: true },
      ];
    return null;
  });
  const page = vi.fn();
  const onVersion = vi.fn();
  render(
    <TestReads>
      <ArtifactPageNavigation value={page}>
        <ArtifactTabStage id={artifactView.id} active onVersion={onVersion} />
      </ArtifactPageNavigation>
    </TestReads>,
  );
  await screen.findByText("2 handoffs started from v1");
  await userEvent.click(screen.getByRole("button", { name: "Choose one" }));
  expect(page).toHaveBeenCalledWith(expect.objectContaining({ choose: true }));

  await userEvent.click(screen.getByRole("button", { name: "Version 2" }));
  await userEvent.click(
    await screen.findByRole("menuitemradio", { name: "v1" }),
  );
  expect(onVersion).toHaveBeenCalledWith("version-1");
});

test("A File picked in the details opens in the tab, and leads back", async () => {
  const file = (name: string, primary: boolean) => ({
    name,
    role: "file",
    primary,
    file_id: name,
    filename: name,
    size_bytes: 2,
    locator: `file-${name}`,
    target: null,
    missing: null,
  });
  mockIPC((command) => {
    if (command === "artifact_open")
      return {
        ...artifactView,
        artifact_type: "file",
        files: [file("index.bin", true), file("coast.bin", false)],
      };
    if (command === "artifact_versions") return [savedVersion];
    return null;
  });
  render(
    <TestReads>
      <ArtifactTabStage id={artifactView.id} active onVersion={() => {}} />
    </TestReads>,
  );
  await userEvent.click(
    await screen.findByRole("button", { name: "Artifact details" }),
  );
  await userEvent.click(screen.getByRole("button", { name: /coast\.bin/ }));
  await screen.findByText("coast.bin · v1");
  await userEvent.click(screen.getByRole("button", { name: "Preview" }));
  expect(screen.queryByText("coast.bin · v1")).toBeNull();

  // Another version may not have that File, so choosing one shows what it opens with.
  await userEvent.click(
    screen.getByRole("button", { name: "Artifact details" }),
  );
  await userEvent.click(screen.getByRole("button", { name: /coast\.bin/ }));
  await screen.findByText("coast.bin · v1");
  await userEvent.click(screen.getByRole("button", { name: "Version 1" }));
  await userEvent.click(
    await screen.findByRole("menuitemradio", { name: /^v1/ }),
  );
  expect(screen.queryByText("coast.bin · v1")).toBeNull();
});

test("A Design whose File was removed says so beside the Chat, with no way back to offer", async () => {
  mockIPC((command) => {
    if (command === "artifact_open")
      return {
        ...artifactView,
        artifact_type: "design",
        title: "Checkout",
        files: [
          {
            name: "index.html",
            role: "primary",
            primary: true,
            file_id: "file-1",
            filename: "index.html",
            size_bytes: 1,
            locator: "file-1/index.html",
            target: null,
            missing: "its File was removed",
            removed: true,
          },
        ],
      };
    if (command === "artifact_versions") return [];
    return null;
  });
  render(
    <TestReads>
      <ArtifactTabStage
        id={artifactView.id}
        version={artifactView.version_id}
        active
        onVersion={() => {}}
      />
    </TestReads>,
  );
  await screen.findByText("This File was removed");
  expect(
    screen.queryByRole("button", { name: "Back to Artifacts" }),
  ).toBeNull();
});

test("A Design's tab keeps Details and favorite in More, and Escape closes the column", async () => {
  mockIPC((command) => {
    if (command === "artifact_open")
      return { ...artifactView, artifact_type: "design", links: [] };
    if (command === "artifact_versions") return [];
    if (command === "artifact_design") return { status: "none" };
    return null;
  });
  render(
    <TestReads>
      <ArtifactTabStage id={artifactView.id} active onVersion={() => {}} />
    </TestReads>,
  );
  const more = await screen.findByRole("button", { name: "More" });
  expect(screen.queryByRole("button", { name: "Artifact details" })).toBeNull();

  await userEvent.click(more);
  screen.getByRole("menuitem", { name: "Add favorite" });
  await userEvent.click(screen.getByRole("menuitem", { name: "Details" }));
  await screen.findByRole("complementary", { name: "Artifact details" });
  await userEvent.keyboard("{Escape}");
  expect(
    screen.queryByRole("complementary", { name: "Artifact details" }),
  ).toBeNull();
});

test("Only the current version of a Design takes comments to the Chat beside it", async () => {
  mockIPC((command, payload) => {
    if (command === "artifact_open") {
      const { versionId: version } = payload as { versionId: string | null };
      return {
        ...artifactView,
        artifact_type: "design",
        links: [],
        files: [],
        version_id: version ?? "version-2",
        number: version ? 1 : 2,
        current_version_id: "version-2",
        current_number: 2,
      };
    }
    if (command === "artifact_versions") return [];
    if (command === "artifact_design") return { status: "none" };
    return null;
  });
  const box = new ComposerDraft(NO_ATTACHMENTS);
  function Beside() {
    return <p>beside: {useBesideDesign(box)?.versionId ?? "nothing"}</p>;
  }
  const tab = (version?: string) => (
    <TestReads>
      <BesideChatContext value={{ chatId: "chat", box }}>
        <ArtifactTabStage
          id={artifactView.id}
          version={version}
          active
          onVersion={() => {}}
        />
        <Beside />
      </BesideChatContext>
    </TestReads>
  );
  const { rerender } = render(tab());
  await screen.findByText("beside: version-2");

  rerender(tab("version-1"));

  await screen.findByText("beside: nothing");
});

test("A question read on an earlier version offers no ready answers", async () => {
  const at = "2026-12-22T10:00:00.000Z";
  mockIPC((command) => {
    if (command === "artifact_open")
      return {
        ...artifactView,
        artifact_type: "design",
        links: [],
        files: [],
        version_id: "version-1",
        number: 1,
        current_version_id: "version-2",
        current_number: 2,
      };
    if (command === "artifact_versions") return [];
    if (command === "artifact_design") return { status: "none" };
    if (command === "design_conversation")
      return {
        entries: [
          {
            key: "c:1",
            cursor: "c:1",
            version_id: null,
            at,
            body: {
              kind: "comment",
              comment: {
                pin: {
                  discussion_id: "q1",
                  words: "Which colour?",
                  pinned: null,
                  resolved: false,
                  shared: true,
                  reply: null,
                  more: [],
                },
                by: "Codex",
                question: {
                  discussion_id: "q1",
                  artifact_id: artifactView.id,
                  title: "Checkout",
                  question: "Which colour?",
                  answers: ["Green", "Blue"],
                  asked_by: "Codex",
                  asked_at: at,
                  open: true,
                  pinned: null,
                  chat_id: "chat",
                  agent_id: null,
                },
              },
            },
          },
        ],
        before: null,
        chapters: [],
        open: 1,
      };
    return null;
  });
  render(
    <TestReads>
      <ArtifactTabStage
        id={artifactView.id}
        version="version-1"
        active
        onVersion={() => {}}
      />
    </TestReads>,
  );
  await userEvent.click(
    await screen.findByRole("button", { name: /Discussion/ }),
  );
  await screen.findByText("Which colour?");
  expect(screen.queryByRole("button", { name: "Green" })).toBeNull();
});
