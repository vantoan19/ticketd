// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import type { Presentation } from "@/lib/api/artifact-viewers";
import { TestReads } from "@/lib/workspace-reads/testing";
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
