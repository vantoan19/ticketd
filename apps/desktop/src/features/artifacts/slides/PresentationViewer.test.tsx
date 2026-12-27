// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import type { Presentation } from "@/lib/api/artifact-viewers";
import { TestReads } from "@/lib/workspace-reads/testing";
import { PreviewDiscussionContext } from "../preview-discussion";
import type { ViewerPlace } from "../viewer-place";
import { PresentationViewer } from "./PresentationViewer";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  clearMocks();
});

const slide = (id: number, missing: string[] = []) => ({
  id,
  background: null,
  shapes: [],
  missing,
});

const file = {
  name: "Weekly review.pptx",
  filename: "Weekly review.pptx",
  role: "primary",
  primary: true,
  file_id: "file",
  size_bytes: 1,
  locator: "attachment:file",
  target: "file~revision",
  missing: null,
};

test("keys step through the deck and report the slide with its ID", async () => {
  const content: Presentation = {
    kind: "deck",
    deck: {
      width: 960,
      height: 540,
      slides: [slide(300), slide(301), slide(302, ["a chart"])],
      pictures: [],
    },
  };
  mockIPC((command) =>
    command === "artifact_presentation" ? content : undefined,
  );
  const onPlace = vi.fn<(place: ViewerPlace) => void>();
  const user = userEvent.setup();
  render(
    <PresentationViewer
      artifactId="artifact"
      versionId="version"
      file={file}
      onPlace={onPlace}
    />,
    { wrapper: TestReads },
  );

  (await screen.findByRole("region")).focus();
  await user.keyboard("{End}");
  expect(onPlace).toHaveBeenLastCalledWith({
    kind: "slide",
    number: 3,
    id: 302,
  });
  expect(screen.getByRole("status").textContent).toContain("a chart");
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Next slide" })
      .disabled,
  ).toBe(true);
  await user.keyboard("{Home}");
  expect(screen.queryByRole("status")).toBeNull();
});

const deckOf = (ids: number[]) => {
  const content: Presentation = {
    kind: "deck",
    deck: {
      width: 960,
      height: 540,
      slides: ids.map((id) => slide(id)),
      pictures: [],
    },
  };
  mockIPC((command) =>
    command === "artifact_presentation" ? content : undefined,
  );
};

test("a comment is made on the slide on screen, by the slide's own ID", async () => {
  deckOf([300, 301]);
  const onFacts = vi.fn();
  const pick = vi.fn();
  const user = userEvent.setup();
  render(
    <PreviewDiscussionContext
      value={{
        onFacts,
        marks: {
          pins: [],
          open: vi.fn(),
          pick,
          relocating: false,
          cancel: vi.fn(),
        },
      }}
    >
      <PresentationViewer
        artifactId="artifact"
        versionId="version"
        file={file}
        entry={{ kind: "slide", number: 2, id: 301 }}
      />
    </PreviewDiscussionContext>,
    { wrapper: TestReads },
  );

  await user.click(
    await screen.findByRole("button", { name: "Comment on slide" }),
  );
  expect(pick).toHaveBeenCalledWith({
    kind: "slide",
    number: 2,
    id: 301,
    title: "",
  });
  expect(onFacts).toHaveBeenLastCalledWith({
    member: file.name,
    picture: false,
    places: null,
    exact: "slide",
  });
});

test.each([
  ["reordered", [302, 300, 301], "3 / 3", null],
  [
    "removed",
    [300, 302],
    "1 / 2",
    "Slide 2 is not in this version. Showing the start.",
  ],
])(
  "a reviewed slide that was %s in a later version is not replaced by another",
  async (_change, ids, count, notice) => {
    deckOf(ids);
    render(
      <PresentationViewer
        artifactId="artifact"
        versionId="later"
        file={file}
        entry={{ kind: "slide", number: 2, id: 301 }}
      />,
      { wrapper: TestReads },
    );

    expect((await screen.findByText(count)).textContent).toBe(count);
    if (notice)
      expect(screen.getByRole("status").textContent).toContain(notice);
    else expect(screen.queryByRole("status")).toBeNull();
  },
);
