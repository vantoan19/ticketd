// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { artifactView } from "../organize/test-fixtures";
import { ArtifactPageNavigation } from "./artifact-open";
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
          onVersion={() => {}}
        />
      </ArtifactPageNavigation>
    </TestReads>,
  );
  await userEvent.click(
    await screen.findByRole("button", { name: "Expand Artifact" }),
  );
  expect(page).toHaveBeenCalledWith({
    id: artifactView.id,
    version: artifactView.version_id,
    entry: undefined,
    expanded: true,
  });
});
