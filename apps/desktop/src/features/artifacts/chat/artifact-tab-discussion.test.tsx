// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useContext, useEffect } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { forgetKept } from "@/features/discussions/kept";
import { returned, returnToDiscussion } from "@/features/discussions/return-to";
import { discussions, type Discussion } from "@/lib/api/discussions";
import { TestReads } from "@/lib/workspace-reads/testing";
import { artifactView } from "../organize/test-fixtures";
import { PreviewDiscussionContext } from "../preview-discussion";
import { ArtifactTabStage } from "./ArtifactTabStage";

// The viewer stands in as a picture: it says so, and draws what the discussion puts on it.
vi.mock("../ArtifactStage", () => ({
  ArtifactStage: function Picture() {
    const discussion = useContext(PreviewDiscussionContext);
    const onFacts = discussion?.onFacts;
    useEffect(() => {
      onFacts?.({ member: "cover.png", picture: true, places: null });
    }, [onFacts]);
    return <div>{discussion?.overlay}</div>;
  },
}));
vi.mock("@/lib/api/discussions", () => ({
  discussions: {
    seen: vi.fn(async () => {}),
    list: vi.fn(),
    startArtifact: vi.fn(),
    relocateArtifact: vi.fn(),
    thread: vi.fn(),
    reply: vi.fn(),
    setResolved: vi.fn(),
  },
}));
vi.mock("@/lib/api/agent-requests", () => ({
  agentRequests: {
    list: vi.fn(async () => []),
    preview: vi.fn(),
    send: vi.fn(),
    stop: vi.fn(),
  },
}));
vi.mock("@/lib/api/advice", () => ({
  adviceClient: { asked: vi.fn(async () => []) },
}));
vi.mock("@/features/agents/client", () => ({
  agentsClient: { list: vi.fn(async () => []) },
}));
vi.mock("@/lib/api/agent-work", () => ({
  agentWork: { list: vi.fn(async () => []) },
}));

Element.prototype.scrollIntoView = () => {};
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

const reviewed = {
  revision_id: null,
  payload_id: "p1",
  filename: "cover.png",
  locator: {
    kind: "image_region" as const,
    x: 1000,
    y: 2000,
    width: 500,
    height: 250,
  },
  artifact: { version_id: "version-1", member: "cover.png" },
};
const pinned: Discussion = {
  id: "d1",
  source: { kind: "artifact", id: artifactView.id },
  anchor: null,
  file: {
    pinned: reviewed,
    original: reviewed,
    reviewed_available: true,
    version_number: 1,
    original_version_number: 1,
  },
  anchor_state: { state: "attached", occurrence: 0 },
  resolved_at: null,
  created_at: "2026-12-22T10:00:00.000Z",
  updated_at: "2026-12-22T10:00:00.000Z",
  entry_count: 1,
  first_entry: {
    id: "d1-entry",
    discussion_id: "d1",
    parent_id: null,
    body: "Too dark",
    editing_agent: null,
    created_at: "2026-12-22T10:00:00.000Z",
    updated_at: "2026-12-22T10:00:00.000Z",
  },
  outcomes: [],
};

function listed(...items: Discussion[]) {
  vi.mocked(discussions.list).mockResolvedValue({
    discussions: items,
    next_offset: null,
  });
  vi.mocked(discussions.thread).mockResolvedValue({
    discussion: pinned,
    entries: [pinned.first_entry!],
    next_offset: null,
  });
}

const cover = {
  name: "cover.png",
  role: "image",
  primary: true,
  file_id: "file-1",
  filename: "cover.png",
  size_bytes: 2,
  locator: "file-cover",
  target: null,
  missing: null,
};

/** The tab on a version of a picture whose current version is that one. */
function show(version: number, active = true) {
  mockIPC((command) => {
    if (command === "artifact_open")
      return {
        ...artifactView,
        archived: false,
        version_id: `version-${version}`,
        number: version,
        current_version_id: `version-${version}`,
        current_number: version,
        files: [cover],
      };
    if (command === "artifact_versions") return [];
    return null;
  });
  const onVersion = vi.fn();
  const tab = (active: boolean) => (
    <TestReads>
      <ArtifactTabStage
        id={artifactView.id}
        active={active}
        onVersion={onVersion}
      />
    </TestReads>
  );
  const { rerender } = render(tab(active));
  return { onVersion, setActive: (next: boolean) => rerender(tab(next)) };
}

const button = (name: string) => screen.findByRole("button", { name });
const pressed = async (name: string) =>
  (await button(name)).getAttribute("aria-pressed");

beforeEach(() => {
  vi.clearAllMocks();
  forgetKept();
  returned();
  listed();
});

afterEach(() => {
  cleanup();
  clearMocks();
});

test("Discussion and details take the same place, one at a time", async () => {
  const user = userEvent.setup();
  show(1);
  await user.click(await button("Discussion"));
  expect(await pressed("Discussion")).toBe("true");
  expect(await pressed("Artifact details")).toBe("false");

  screen.getByLabelText("New comment");

  // Focus went into the panel, so Escape closes it and gives the button back.
  await user.keyboard("{Escape}");
  expect(await pressed("Discussion")).toBe("false");
  expect(document.activeElement).toBe(await button("Discussion"));

  await user.click(await button("Artifact details"));
  expect(await pressed("Artifact details")).toBe("true");
  expect(screen.queryByLabelText("New comment")).toBeNull();
});

test("Escape still closes the panel after a comment was opened from its list", async () => {
  const user = userEvent.setup();
  const second = {
    ...pinned,
    id: "d2",
    first_entry: { ...pinned.first_entry!, id: "d2-entry", body: "Too light" },
  };
  listed(pinned, second);
  show(1);
  await user.click(await button("Discussion"));
  await user.click(await screen.findByText("Too dark"));
  await button("All discussions");

  await user.keyboard("{Escape}");
  expect(await pressed("Discussion")).toBe("false");
});

test("An answer in a tab out of view stays unread until the tab is shown", async () => {
  const user = userEvent.setup();
  listed(pinned);
  const { setActive } = show(1, false);
  await user.click(await button("Discussion"));
  await screen.findByText("Too dark");
  expect(discussions.seen).not.toHaveBeenCalled();

  setActive(true);
  await vi.waitFor(() => expect(discussions.seen).toHaveBeenCalledWith(["d1"]));
});

test("A comment written in the tab names the version and File on screen", async () => {
  const user = userEvent.setup();
  vi.mocked(discussions.startArtifact).mockResolvedValue(pinned);
  show(2);
  await user.click(await button("Discussion"));
  await user.type(screen.getByLabelText("New comment"), "Too dark");
  await user.click(screen.getByRole("button", { name: "Comment" }));

  expect(discussions.startArtifact).toHaveBeenCalledWith(
    artifactView.id,
    { versionId: "version-2", member: "cover.png", locator: { kind: "whole" } },
    "Too dark",
    expect.any(String),
  );
});

test("A comment that is saved late leaves focus where the person has gone", async () => {
  const user = userEvent.setup();
  let saved: (saved: Discussion) => void = () => {};
  vi.mocked(discussions.startArtifact).mockReturnValue(
    new Promise((resolve) => (saved = resolve)),
  );
  render(<input aria-label="Message" />);
  show(1);
  await user.click(await button("Discussion"));
  await user.type(screen.getByLabelText("New comment"), "Too dark");
  await user.click(screen.getByRole("button", { name: "Comment" }));
  await user.click(screen.getByLabelText("Message"));

  listed(pinned);
  saved(pinned);
  await screen.findByText("Too dark");
  await vi.waitFor(() =>
    expect(screen.queryByLabelText("New comment")).toBeNull(),
  );
  expect(document.activeElement).toBe(screen.getByLabelText("Message"));
});

test("A pin on the picture opens its thread", async () => {
  const user = userEvent.setup();
  listed(pinned);
  show(1);
  await user.click(await button("Pin 1"));

  expect(await pressed("Discussion")).toBe("true");
  await screen.findByText("Too dark");
});

test("Relocate hides the panel over the tab, to pick on the preview", async () => {
  const user = userEvent.setup();
  listed(pinned);
  vi.mocked(discussions.relocateArtifact).mockResolvedValue(pinned);
  show(2);
  await user.click(await button("Discussion"));
  await user.click(await button("Relocate…"));
  expect(await pressed("Discussion")).toBe("false");
  await user.keyboard("{Enter}{Enter}");

  expect(discussions.relocateArtifact).toHaveBeenCalledWith(
    "d1",
    {
      versionId: "version-2",
      member: "cover.png",
      locator: expect.objectContaining({ kind: "image_region" }),
    },
    expect.any(String),
  );
});

test("The original of a comment opens in this tab", async () => {
  const user = userEvent.setup();
  listed(pinned);
  const { onVersion } = show(2);
  await user.click(await button("Discussion"));
  await user.click(await button("Open original"));

  expect(onVersion).toHaveBeenCalledWith("version-1");
});

test("The way back from a Chat is left to the page", async () => {
  listed(pinned);
  returnToDiscussion({ sourceId: artifactView.id, discussionId: "d1" });
  const { onVersion } = show(1);
  // The comments are read, so the tab has had its chance to answer.
  await button("Pin 1");

  expect(await pressed("Discussion")).toBe("false");
  expect(onVersion).not.toHaveBeenCalled();
});
