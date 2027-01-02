// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import type { Presentation } from "@/lib/api/artifact-viewers";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ArtifactThumb } from "./ArtifactThumb";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  clearMocks();
});

const deck = { artifactId: "artifact", versionId: "version", member: "a.pptx" };

function cover(content: Presentation) {
  mockIPC((command) =>
    command === "artifact_presentation" ? content : undefined,
  );
  const { container } = render(
    <ArtifactThumb
      type="presentation"
      thumbnail={null}
      primary="a.pptx"
      version={deck}
    />,
    { wrapper: TestReads },
  );
  return () => container.querySelector("[data-drawn]");
}

test("a deck shows its first slide in place of the drawn cover", async () => {
  const drawn = cover({
    kind: "deck",
    deck: {
      width: 960,
      height: 540,
      slides: [{ id: 300, background: null, shapes: [], missing: [] }],
      pictures: [],
    },
  });
  expect(drawn()).not.toBeNull();
  await waitFor(() => expect(drawn()).toBeNull());
});
