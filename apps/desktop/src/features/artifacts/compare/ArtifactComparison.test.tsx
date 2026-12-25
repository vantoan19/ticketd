// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, test, vi } from "vitest";
import { openPdf } from "@/features/attachments/pdf-document";
import type { ArtifactVersionSummary, ArtifactView } from "@/lib/api/artifacts";
import { TestReads } from "@/lib/workspace-reads/testing";
import { fakePdf } from "@/test/fake-pdf";
import { artifactView } from "../organize/test-fixtures";
import { ArtifactComparison } from "./ArtifactComparison";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  Channel: class {},
  convertFileSrc: (path: string, protocol: string) =>
    `${protocol}://localhost/${path}`,
}));
vi.mock("@/features/attachments/pdf-document", () => ({
  openPdf: vi.fn(),
  PdfUnreadable: class PdfUnreadable extends Error {},
}));
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const view = (version: string): ArtifactView => ({
  ...artifactView,
  artifact_type: "file",
  version_id: version,
  files: [
    {
      name: "guide.pdf",
      role: "primary",
      primary: true,
      file_id: "guide",
      filename: "guide.pdf",
      size_bytes: 2048,
      locator: "attachments/guide.pdf",
      target: `guide~${version}`,
      missing: null,
    },
  ],
});

const version = (number: number): ArtifactVersionSummary => ({
  id: `v${number}`,
  number,
  current: number === 2,
  saved_at: "2026-12-25T09:00:00Z",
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
});

/** v1 is a two-page guide, v2 a three-page one. */
function serve({ failing }: { failing?: string } = {}) {
  let pages = 2;
  vi.mocked(openPdf).mockImplementation(async (bytes) => {
    pages = bytes[0] === 1 ? 2 : 3;
    return fakePdf(pages).document;
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const { id, versionId } = (args ?? {}) as {
      id?: string;
      versionId?: string;
    };
    if (command === "artifact_open") {
      if (versionId === failing)
        throw { code: "workspace_locked", message: "The Workspace is busy." };
      return view(versionId!);
    }
    if (command === "attachment_workspace_id") return "workspace";
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((each) => ({
        id: each,
        state: "downloaded",
        progress: null,
      }));
    if (command === "attachment_pdf")
      return new Uint8Array([id!.endsWith("v1") ? 1 : 2]);
    if (command === "attachment_preview")
      return {
        attachment: {
          id: id!.split("~")[0],
          display_name: "guide.pdf",
          original_filename: "guide.pdf",
          size_bytes: 2048,
          kind: "local_snapshot",
          locator: `attachments/${id}`,
        },
        status: "available",
        media_type: null,
        pdf: true,
        can_open: true,
        message: null,
        usage: { total: 0, entries: [], legacy_drafts_pending: false },
      };
    return null;
  });
}

function show() {
  render(
    <ArtifactComparison
      view={view("v2")}
      start={[
        { version: "v1", name: "guide.pdf" },
        { version: "v2", name: "guide.pdf" },
      ]}
      versions={[version(2), version(1)]}
    />,
    { wrapper: TestReads },
  );
  const pane = (label: string) =>
    within(screen.getByRole("region", { name: label }));
  return { left: pane("guide.pdf, v1"), right: pane("guide.pdf, v2") };
}

test("each side keeps its own page and zoom", async () => {
  serve();
  const { left, right } = show();
  await left.findByText("1 / 2");
  await right.findByText("1 / 3");
  const zoom = () => right.getByRole("button", { name: /^Fit, / }).textContent;
  const before = zoom();

  // Zooming first: jsdom cannot scroll, so a zoom reads the first page again.
  fireEvent.click(left.getByRole("button", { name: "Zoom in" }));
  fireEvent.click(left.getByRole("button", { name: "Next page" }));

  await left.findByText("2 / 2");
  right.getByText("1 / 3");
  expect(left.getByRole("button", { name: /^Fit, / }).textContent).not.toBe(
    before,
  );
  expect(zoom()).toBe(before);
});

test("a side that fails offers Retry and the other keeps working", async () => {
  serve({ failing: "v1" });
  const { left, right } = show();

  await left.findByRole("button", { name: "Retry" });
  await right.findByText("1 / 3");
  fireEvent.click(right.getByRole("button", { name: "Next page" }));
  await right.findByText("2 / 3");
});
