// @vitest-environment jsdom
import {
  act,
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect, useState } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { agentsClient } from "@/features/agents/client";
import { forgetKept } from "@/features/discussions/kept";
import { returned, returnToDiscussion } from "@/features/discussions/return-to";
import { agentRequests } from "@/lib/api/agent-requests";
import { designConversation } from "@/lib/api/design-conversation";
import { designWaiting, type DesignWaiting } from "@/lib/api/design-waiting";
import type { ArtifactView } from "@/lib/api/artifacts";
import { discussions, type Discussion } from "@/lib/api/discussions";
import { artifactView } from "../organize/test-fixtures";
import { useArtifactDiscussions } from "./use-artifact-discussions";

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
    list: vi.fn(),
    preview: vi.fn(),
    send: vi.fn(),
    stop: vi.fn(),
  },
}));
vi.mock("@/lib/api/design-conversation", () => ({
  designConversation: { page: vi.fn() },
}));
vi.mock("@/lib/api/design-waiting", () => ({
  designWaiting: {
    list: vi.fn(),
    numbers: vi.fn(),
    changed: vi.fn(async () => () => {}),
  },
}));
vi.mock("@/lib/api/advice", () => ({
  adviceClient: { asked: vi.fn(async () => []) },
}));
vi.mock("@/features/agents/client", () => ({
  agentsClient: { list: vi.fn() },
}));
vi.mock("@/lib/api/agent-work", () => ({
  agentWork: { list: vi.fn(async () => []) },
}));

const region = {
  kind: "image_region" as const,
  x: 1000,
  y: 2000,
  width: 500,
  height: 250,
};

function discussion(
  id: string,
  body: string,
  patch: Partial<Discussion> = {},
  locator: NonNullable<Discussion["file"]>["pinned"]["locator"] = region,
): Discussion {
  const reviewed = {
    revision_id: null,
    payload_id: "p1",
    filename: "cover.png",
    locator,
    artifact: { version_id: "version-1", member: "cover.png" },
  };
  return {
    id,
    source: { kind: "artifact", id: "artifact-1" },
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
      id: `${id}-entry`,
      discussion_id: id,
      parent_id: null,
      body,
      editing_agent: null,
      created_at: "2026-12-22T10:00:00.000Z",
      updated_at: "2026-12-22T10:00:00.000Z",
    },
    outcomes: [],
    ...patch,
  };
}

const PDF = {
  kind: "pdf_region" as const,
  page: 2,
  x: 1000,
  y: 2000,
  width: 500,
  height: 1000,
  excerpt: "Keep the order pending",
};
const PASSAGE = {
  kind: "html_passage" as const,
  page: "cover.png",
  selector: "#sizes > button",
  quote: "50 x 70 cm",
  heading: "Paper sizes",
  excerpt: "50 x 70 cm",
};
const PICKED = {
  page: "cover.png",
  selector: "#frame",
  quote: "Frame",
  heading: "",
  excerpt: "Frame",
};

const RANGE = { kind: "time" as const, start_ms: 4000, end_ms: 7000 };

const view = (
  version: number,
  type: ArtifactView["artifact_type"] = artifactView.artifact_type,
): ArtifactView => ({
  ...artifactView,
  artifact_type: type,
  version_id: `version-${version}`,
  number: version,
  current_version_id: `version-${version}`,
  current_number: version,
  files: [
    { name: "cover.png", filename: "cover.png", primary: true },
  ] as ArtifactView["files"],
});

const onShowPlace = vi.fn();

/** A recording of ten seconds, as far as returning to a time needs one. */
const recording = document.createElement("audio");
Object.defineProperty(recording, "readyState", { value: 1 });
Object.defineProperty(recording, "duration", { value: 10 });
recording.pause = () => {};
Object.defineProperty(recording, "currentTime", { value: 0, writable: true });

function Harness({
  version,
  places = null,
  picture = places === null,
  narrow = false,
  exact,
  type,
}: {
  version: number;
  type?: ArtifactView["artifact_type"];
  places?: "pdf" | "html" | "media" | null;
  picture?: boolean;
  narrow?: boolean;
  exact?: "slide";
}) {
  const [open, setOpen] = useState(false);
  const { button, panel, preview } = useArtifactDiscussions({
    view: view(version, type),
    member: null,
    open,
    narrow,
    onOpenChange: setOpen,
    onShowPlace,
  });
  const { onFacts } = preview;
  useEffect(() => {
    onFacts({ member: "cover.png", picture, places, exact });
  }, [onFacts, picture, places, exact]);
  return (
    <>
      {button}
      <div>{preview.overlay}</div>
      <output aria-label="Page shown">
        {JSON.stringify(preview.pdf?.show)}
      </output>
      <output aria-label="Waiting for a slide">
        {String(preview.marks?.relocating)}
      </output>
      <output aria-label="Picking">{String(preview.html?.picking)}</output>
      <output aria-label="Passage shown">
        {JSON.stringify(preview.html?.show)}
      </output>
      <button type="button" onClick={() => preview.html?.onPicked(PICKED)}>
        Pick in report
      </button>
      <button
        type="button"
        onClick={() => preview.html?.onPickEnded("cancelled")}
      >
        Escape in report
      </button>
      <button type="button" onClick={() => preview.media?.onPlayer(recording)}>
        Show recording
      </button>
      <button
        type="button"
        onClick={() => preview.markTime?.({ start_ms: 4000, end_ms: 7000 })}
      >
        Mark range
      </button>
      {panel}
    </>
  );
}

function listed(...items: Discussion[]) {
  vi.mocked(discussions.list).mockResolvedValue({
    discussions: items,
    next_offset: null,
  });
  vi.mocked(discussions.thread).mockImplementation(async (id) => {
    const found = items.find((item) => item.id === id)!;
    return {
      discussion: found,
      entries: [found.first_entry!],
      next_offset: null,
    };
  });
}

async function openPanel(user: ReturnType<typeof userEvent.setup>) {
  await user.click(await screen.findByRole("button", { name: /^Discussion/ }));
}

// The recipient list measures itself.
Element.prototype.scrollIntoView = () => {};
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

beforeEach(() => {
  vi.resetAllMocks();
  forgetKept();
  returned();
  listed();
  vi.mocked(agentsClient.list).mockResolvedValue([]);
  vi.mocked(agentRequests.list).mockResolvedValue([]);
  vi.mocked(designWaiting.list).mockResolvedValue([]);
  vi.mocked(designWaiting.numbers).mockResolvedValue({});
  // Nothing of the conversation has answered: the button counts the Discussions.
  vi.mocked(designConversation.page).mockRejectedValue(new Error("unread"));
});

// No globals here, so nothing unmounts by itself: a screen left over from one test
// would answer the next one's return from a Chat.
afterEach(cleanup);

describe("Artifact discussions", () => {
  test("every discussion is listed by place, open and resolved apart", async () => {
    const user = userEvent.setup();
    listed(
      discussion("d1", "Too dark"),
      discussion("d2", "Still dark"),
      discussion("d3", "Fixed", { resolved_at: "2026-12-23T10:00:00.000Z" }),
      discussion("d4", "Which season?", {}, { kind: "whole" }),
    );
    render(<Harness version={2} />);
    await openPanel(user);

    const place = await screen.findByRole("region", { name: "Region" });
    within(place).getByText("Too dark");
    within(place).getByText("Still dark");
    within(place).getByText("On v1");
    within(place).getByRole("button", { name: /1 resolved here/ });
    screen.getByRole("region", { name: "Whole File" });
    expect(screen.queryByText("Fixed")).toBeNull();
    screen.getByRole("radio", { name: /Open\s*3/ });
    await user.click(screen.getByRole("radio", { name: /Resolved\s*1/ }));
    screen.getByText("Fixed");
  });

  test("another version shows no pin and offers the original or a move", async () => {
    const user = userEvent.setup();
    listed(discussion("d1", "Too dark", {}, { kind: "whole" }));
    vi.mocked(discussions.relocateArtifact).mockResolvedValue(
      discussion("d1", "Too dark"),
    );
    render(<Harness version={2} />);
    await openPanel(user);

    await screen.findByText("Pinned to v1");
    await user.click(screen.getByRole("button", { name: "Open original" }));
    expect(onShowPlace).toHaveBeenCalledWith({
      versionId: "version-1",
      member: "cover.png",
    });
    expect(discussions.relocateArtifact).not.toHaveBeenCalled();
  });

  test("a comment on the whole File of this version has nothing to open", async () => {
    const user = userEvent.setup();
    listed(discussion("d1", "Too dark", {}, { kind: "whole" }));
    render(<Harness version={1} />);
    await openPanel(user);

    await screen.findByText("Too dark");
    expect(screen.queryByRole("button", { name: "Open original" })).toBeNull();
  });

  test("a region is moved only to the spot picked on this version", async () => {
    const user = userEvent.setup();
    listed(discussion("d1", "Too dark"));
    vi.mocked(discussions.relocateArtifact).mockResolvedValue(
      discussion("d1", "Too dark"),
    );
    render(<Harness version={2} />);
    await openPanel(user);
    expect(screen.queryByRole("button", { name: "Pin 1" })).toBeNull();

    await user.click(await screen.findByRole("button", { name: "Relocate…" }));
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
    expect(discussions.startArtifact).not.toHaveBeenCalled();
  });

  test("a comment on a region starts no Chat", async () => {
    const user = userEvent.setup();
    vi.mocked(discussions.startArtifact).mockResolvedValue(
      discussion("d1", "Here"),
    );
    render(<Harness version={1} />);
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Pick a region" }));
    await user.keyboard("{Enter}{Enter}");
    await user.type(screen.getByLabelText("New comment"), "Here");
    await user.click(screen.getByRole("button", { name: "Comment" }));

    expect(discussions.startArtifact).toHaveBeenCalledWith(
      "artifact-1",
      {
        versionId: "version-1",
        member: "cover.png",
        locator: expect.objectContaining({ kind: "image_region" }),
      },
      "Here",
      expect.any(String),
    );
    expect(agentRequests.send).not.toHaveBeenCalled();
  });

  test("coming back from the Chat shows the pinned version and region", async () => {
    listed(discussion("d1", "Too dark"));
    returnToDiscussion({ sourceId: "artifact-1", discussionId: "d1" });
    render(<Harness version={2} />);

    await screen.findByText("Too dark");
    await waitFor(() =>
      expect(onShowPlace).toHaveBeenCalledWith({
        versionId: "version-1",
        member: "cover.png",
      }),
    );
  });

  test("coming back from the Chat turns to the PDF page on its version", async () => {
    listed(discussion("d1", "Too vague", {}, PDF));
    returnToDiscussion({ sourceId: "artifact-1", discussionId: "d1" });
    render(<Harness version={1} places="pdf" />);

    await waitFor(() =>
      expect(screen.getByLabelText("Page shown").textContent).toBe(
        JSON.stringify({ page: 2, y: 2500 }),
      ),
    );
  });

  test("coming back from the Chat outlines the place in the report", async () => {
    listed(discussion("d1", "Which size?", {}, PASSAGE));
    returnToDiscussion({ sourceId: "artifact-1", discussionId: "d1" });
    render(<Harness version={1} places="html" />);

    await waitFor(() =>
      expect(screen.getByLabelText("Passage shown").textContent).toContain(
        "#sizes > button",
      ),
    );
  });

  test("another version is never scrolled to a pin of this one", async () => {
    const user = userEvent.setup();
    listed(discussion("d1", "Too vague", {}, PDF));
    render(<Harness version={2} places="pdf" />);
    await openPanel(user);

    await screen.findByText("Pinned to v1");
    expect(screen.queryByRole("button", { name: "Show place" })).toBeNull();
    expect(screen.getByLabelText("Page shown").textContent).toBe("null");
    screen.getByText("“Keep the order pending”");
  });

  test("a report place moves only when picked, and Escape keeps it", async () => {
    const user = userEvent.setup();
    listed(discussion("d1", "Which size?", {}, PASSAGE));
    vi.mocked(discussions.relocateArtifact).mockResolvedValue(
      discussion("d1", "Which size?"),
    );
    render(<Harness version={2} places="html" />);
    await openPanel(user);

    await user.click(await screen.findByRole("button", { name: "Relocate…" }));
    await user.click(screen.getByRole("button", { name: "Escape in report" }));
    await user.click(screen.getByRole("button", { name: "Relocate…" }));
    expect(discussions.relocateArtifact).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Pick in report" }));

    expect(discussions.relocateArtifact).toHaveBeenCalledWith(
      "d1",
      {
        versionId: "version-2",
        member: "cover.png",
        locator: { kind: "html_passage", ...PICKED },
      },
      expect.any(String),
    );
  });

  test("closing the panel ends a move, so the next place never moves it", async () => {
    const user = userEvent.setup();
    listed(discussion("d1", "Which size?", {}, PASSAGE));
    render(<Harness version={2} places="html" />);
    await openPanel(user);

    await user.click(await screen.findByRole("button", { name: "Relocate…" }));
    expect(screen.getByLabelText("Picking").textContent).toBe("true");
    await openPanel(user);
    expect(screen.getByLabelText("Picking").textContent).toBe("false");
    await user.click(screen.getByRole("button", { name: "Pick in report" }));

    expect(discussions.relocateArtifact).not.toHaveBeenCalled();
    await openPanel(user);
    await screen.findByText("Pinned to v1");
    expect(screen.queryByText("Choose a new location")).toBeNull();
  });

  test("a comment sent without the region it was picking ends the picking", async () => {
    const user = userEvent.setup();
    vi.mocked(discussions.startArtifact).mockResolvedValue(
      discussion("d1", "Too dark", {}, { kind: "whole" }),
    );
    render(<Harness version={1} />);
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Pick a region" }));
    screen.getByLabelText(/^Pick a region\. Arrows move/);
    await user.type(screen.getByLabelText("New comment"), "Too dark");
    await user.click(screen.getByRole("button", { name: "Comment" }));

    await waitFor(() =>
      expect(
        screen.queryByLabelText(/^Pick a region\. Arrows move/),
      ).toBeNull(),
    );
  });

  test("Escape gives up moving a comment to another slide", async () => {
    const user = userEvent.setup();
    listed(
      discussion(
        "d1",
        "Too long",
        {},
        { kind: "slide", number: 1, id: 1, title: "Plan" },
      ),
    );
    render(
      <>
        <input aria-label="Message" />
        <Harness version={2} picture={false} exact="slide" narrow />
      </>,
    );
    await openPanel(user);
    await user.click(await screen.findByRole("button", { name: "Relocate…" }));
    const waiting = screen.getByLabelText("Waiting for a slide");
    expect(waiting.textContent).toBe("true");

    // The Chat beside it has its own use for the key.
    await user.type(screen.getByLabelText("Message"), "{Escape}");
    expect(waiting.textContent).toBe("true");
    act(() => screen.getByLabelText("Message").blur());

    await user.keyboard("{Escape}");
    expect(waiting.textContent).toBe("false");
  });

  test("a narrow window shows the preview to pick on, then the thread", async () => {
    const user = userEvent.setup();
    listed(discussion("d1", "Which size?", {}, PASSAGE));
    vi.mocked(discussions.relocateArtifact).mockResolvedValue(
      discussion("d1", "Which size?"),
    );
    render(<Harness version={2} places="html" narrow />);
    await openPanel(user);

    await user.click(await screen.findByRole("button", { name: "Relocate…" }));
    expect(screen.queryByText("Which size?")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Pick in report" }));

    expect(discussions.relocateArtifact).toHaveBeenCalledTimes(1);
    await screen.findByText("Which size?");
  });

  test("a narrow window steps aside while a place for a new comment is picked", async () => {
    const user = userEvent.setup();
    render(<Harness version={1} places="html" narrow />);
    await openPanel(user);
    await user.type(screen.getByLabelText("New comment"), "Which size?");

    await user.click(screen.getByRole("button", { name: "Pick a place" }));
    expect(screen.queryByLabelText("New comment")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Pick in report" }));

    expect(
      screen.getByLabelText<HTMLTextAreaElement>("New comment").value,
    ).toBe("Which size?");
    screen.getByText("“Frame”");
  });

  test("a narrow window shows a place without the panel over it", async () => {
    const user = userEvent.setup();
    listed(discussion("d1", "Which page?", {}, PDF));
    render(<Harness version={1} places="pdf" narrow />);
    await openPanel(user);

    await user.click(await screen.findByRole("button", { name: "Show place" }));

    expect(screen.queryByText("Which page?")).toBeNull();
    expect(screen.getByLabelText("Page shown").textContent).toContain(
      `"page":2`,
    );
  });

  test("a File with no place to pick moves only when told to", async () => {
    const user = userEvent.setup();
    listed(discussion("d1", "Too dark"));
    vi.mocked(discussions.relocateArtifact).mockResolvedValue(
      discussion("d1", "Too dark"),
    );
    render(<Harness version={2} picture={false} />);
    await openPanel(user);

    await user.click(await screen.findByRole("button", { name: "Relocate…" }));
    expect(discussions.relocateArtifact).not.toHaveBeenCalled();
    await user.click(
      screen.getByRole("button", { name: "Move to whole File" }),
    );
    expect(discussions.relocateArtifact).toHaveBeenCalledWith(
      "d1",
      {
        versionId: "version-2",
        member: "cover.png",
        locator: { kind: "whole" },
      },
      expect.any(String),
    );
  });

  test("a moved pin still names where it was first", async () => {
    const user = userEvent.setup();
    const moved = discussion("d1", "Too vague", {}, PDF);
    moved.file!.original = { ...moved.file!.original, locator: PASSAGE };
    listed(moved);
    render(<Harness version={1} places="pdf" />);
    await openPanel(user);

    await user.click(
      await screen.findByRole("button", {
        name: "Original location · v1 · Paper sizes",
      }),
    );
    expect(onShowPlace).toHaveBeenCalledWith({
      versionId: "version-1",
      member: "cover.png",
    });
  });

  test("an unavailable File keeps the words of its place", async () => {
    const user = userEvent.setup();
    const lost = discussion("d1", "Too vague", {}, PDF);
    lost.file!.reviewed_available = false;
    listed(lost);
    render(<Harness version={1} places="pdf" />);
    await openPanel(user);

    await screen.findByText("Not available on this computer");
    screen.getByText("“Keep the order pending”");
    expect(screen.queryByRole("button", { name: "Show place" })).toBeNull();
  });
});

describe("comments on a recording", () => {
  afterEach(cleanup);
  beforeEach(() => {
    recording.currentTime = 0;
  });

  test("returning plays from the pinned time of its own version", async () => {
    const user = userEvent.setup();
    listed(discussion("d1", "Let it ring", {}, RANGE));
    render(<Harness version={1} places="media" />);
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Show recording" }));
    await user.click(
      await screen.findByRole("button", { name: "Play 0:04–0:07" }),
    );

    await waitFor(() => expect(recording.currentTime).toBe(4));
    screen.getByText("0:04 – 0:07");
  });

  test("a shorter replacement keeps the time and offers to move it", async () => {
    const user = userEvent.setup();
    listed(discussion("d1", "Let it ring", {}, RANGE));
    render(<Harness version={2} places="media" />);
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Show recording" }));

    await screen.findByText("Pinned to v1");
    screen.getByText("0:04 – 0:07");
    screen.getByRole("button", { name: "Relocate…" });
    expect(screen.queryByRole("button", { name: /^Play / })).toBeNull();
    expect(recording.currentTime).toBe(0);
    expect(discussions.relocateArtifact).not.toHaveBeenCalled();
  });

  test("a marked range is drafted with its File and version", async () => {
    const user = userEvent.setup();
    render(<Harness version={2} places="media" />);
    await user.click(screen.getByRole("button", { name: "Mark range" }));

    await screen.findByText("At 0:04–0:07");
    screen.getByText("0:04 – 0:07");
  });
});

const DESIGN_PLACE = {
  kind: "design" as const,
  screen: "payment",
  state: "checking",
  flow: "slow",
  step: 2,
  title: "Checking payment",
  selector: "button",
  words: "Pay again",
  control: true,
  x: 8000,
  y: 9200,
  width: 0,
  height: 0,
};
const SLIDE = { kind: "slide" as const, number: 2, id: 257, title: "Coast" };
const CELLS = {
  kind: "cells" as const,
  sheet_id: 1,
  sheet: "Orders",
  range: "D2:D4",
};

const waiting = (id: string, patch: Partial<DesignWaiting> = {}) => ({
  discussion_id: id,
  artifact_id: "artifact-1",
  version_id: "version-2",
  version_number: 2,
  member: "cover.png",
  locator: DESIGN_PLACE,
  words: "Say how long",
  note: false,
  reply: false,
  revision: 1,
  sending: null,
  gone: false,
  ...patch,
});

describe("comments on a Design, a slide and cells", () => {
  test("counts what is open on a Design's button, waiting comments too", async () => {
    listed(
      discussion("d1", "Why?", {}, DESIGN_PLACE),
      discussion(
        "d2",
        "Done",
        { resolved_at: "2026-12-23T10:00:00.000Z" },
        DESIGN_PLACE,
      ),
    );
    // A reply that waits belongs to the comment already counted.
    vi.mocked(designWaiting.list).mockResolvedValue([
      waiting("w1"),
      waiting("d1", { reply: true }),
    ]);
    render(<Harness version={2} type="design" />);

    const button = await screen.findByRole("button", {
      name: "Discussion, 2 open",
    });
    expect(button.textContent).toBe("Discussion2");
  });

  test('"Open" in the panel says the number of its button', async () => {
    const user = userEvent.setup();
    listed(discussion("d1", "Why?", {}, DESIGN_PLACE));
    // The conversation also counts a question that belongs to no comment.
    vi.mocked(designConversation.page).mockResolvedValue({
      entries: [],
      before: null,
      chapters: [],
      open: 2,
    });
    vi.mocked(designWaiting.list).mockResolvedValue([waiting("w1")]);
    render(<Harness version={2} type="design" />);

    await user.click(
      await screen.findByRole("button", { name: "Discussion, 3 open" }),
    );

    await waitFor(() =>
      expect(screen.getByRole("radio", { name: /^Open/ }).textContent).toBe(
        "Open 3",
      ),
    );
  });

  test.each([
    [
      DESIGN_PLACE,
      { kind: "screen", id: "checking", flow: "slow", focus: true },
    ],
    [SLIDE, { kind: "slide", number: 2, id: 257 }],
    [CELLS, { kind: "range", sheet: "Orders", range: "D2:D4" }],
  ])(
    "opens the reviewed place on the way back from a Chat",
    async (locator, place) => {
      listed(discussion("d1", "Why?", {}, locator));
      render(<Harness version={2} />);

      returnToDiscussion({ sourceId: "artifact-1", discussionId: "d1" });

      await waitFor(() =>
        expect(onShowPlace).toHaveBeenCalledWith({
          versionId: "version-1",
          member: "cover.png",
          place,
        }),
      );
    },
  );
});
