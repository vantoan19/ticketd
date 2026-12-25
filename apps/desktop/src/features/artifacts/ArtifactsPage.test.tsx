// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, test } from "vitest";
import type { ArtifactLibraryEntry } from "@/lib/api/artifacts";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ArtifactsPage } from "./ArtifactsPage";
import { artifactView } from "./organize/test-fixtures";

afterEach(() => {
  cleanup();
  clearMocks();
});

const entry = (id: string): ArtifactLibraryEntry => ({
  id,
  title: `Title ${id}`,
  summary: null,
  artifact_type: "file",
  current_version_id: `${id}-1`,
  number: 1,
  changed_at: "2026-12-25T09:00:00Z",
  author: null,
  projects: [],
  plans: [],
  tickets: [],
  tags: [],
  favorite: false,
  archived: false,
  unresolved: false,
  incomplete: false,
  member_count: 1,
  primary: "file.txt",
  primary_filename: "notes.bin",
  thumbnail: null,
});

test("a newly saved Artifact leaves the one being read on screen", async () => {
  let entries = [entry("a")];
  mockIPC((command, args) => {
    if (command === "artifact_library")
      return { entries, total: entries.length };
    if (command === "artifact_library_filters")
      return {
        authors: [],
        by_person: true,
        tags: [],
        tickets: [],
        plans: [],
        projects: [],
      };
    if (command !== "artifact_open") return undefined;
    const { id } = args as { id: string };
    return { ...artifactView, id, title: `Title ${id}`, files: [], links: [] };
  });
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <ArtifactsPage
        places={{ recall: () => undefined, remember: () => {} }}
        links={{
          chat: () => {},
          ticket: () => {},
          plan: () => {},
          document: () => {},
        }}
      />
    </TestReads>,
  );
  await screen.findByRole("region", { name: "Title a" });

  entries = [entry("b"), entry("a")];
  act(() => signal.change());
  await screen.findByRole("button", { name: /Title b/ });
  screen.getByRole("region", { name: "Title a" });
});
