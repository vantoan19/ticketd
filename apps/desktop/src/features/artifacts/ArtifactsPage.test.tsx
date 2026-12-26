// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import type { ArtifactLibraryEntry } from "@/lib/api/artifacts";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ArtifactsPage } from "./ArtifactsPage";
import { freshArtifactsPlace } from "./artifacts-place";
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
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );
  await screen.findByRole("region", { name: "Title a" });

  entries = [entry("b"), entry("a")];
  act(() => signal.change());
  await screen.findByRole("button", { name: /Title b/ });
  screen.getByRole("region", { name: "Title a" });
});

test("Retry on an incomplete version fetches its Files and says which did not come", async () => {
  const asked: unknown[] = [];
  const view = {
    ...artifactView,
    links: [],
    files: [
      {
        name: "cover.png",
        role: "primary",
        primary: true,
        file_id: "file-1",
        filename: "cover.png",
        size_bytes: 1,
        locator: "file-1/cover.png",
        target: null,
        missing: "not on this computer",
      },
    ],
  };
  mockIPC((command, args) => {
    if (command === "artifact_download") asked.push(args);
    if (command === "artifact_open" || command === "artifact_download")
      return view;
    if (command === "artifact_library") return { entries: [], total: 0 };
    return undefined;
  });
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ArtifactsPage
        places={{
          recall: <T,>() =>
            ({
              ...freshArtifactsPlace,
              open: { id: view.id, version: null },
              details: true,
            }) as T,
          remember: () => {},
        }}
        onOpenChat={() => {}}
        links={{ ticket: () => {}, plan: () => {}, document: () => {} }}
      />
    </TestReads>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(asked).toEqual([{ id: view.id, versionId: view.version_id }]),
  );
  // Said in the details, which cover the page when it is one pane wide.
  const alert = await screen.findByText(/Sync could not deliver cover\.png\./);
  expect(alert.closest(".artifacts-details")).not.toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(asked).toHaveLength(2));
});
