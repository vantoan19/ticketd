import type { Meta, StoryObj } from "@storybook/react-vite";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { useLayoutEffect } from "react";
import { AttachmentLibrary } from "@/features/attachments/AttachmentLibrary";
import type { Attachment } from "@/lib/api/attachments";
import { TestReads } from "@/lib/workspace-reads/testing";
import { installWidthQueries } from "@/lib/width-queries";
import {
  attachmentBrowseFixture,
  bridgeDefault,
  registeredFileAvailability,
} from "@/test/bridge-defaults";

const filename =
  "weekly-report-desktop-release-accessibility-keyboard-navigation-and-preview-checks-2026-06-15-approved.txt";
const report = new TextEncoder().encode(
  "Weekly review\nAll three checks passed\n\nKeyboard navigation • Passed\nNarrow layout • Passed\nPreview recovery • Passed",
);
const file: Attachment = {
  id: "release-report",
  display_name: filename,
  original_filename: filename,
  kind: "local_snapshot",
  locator: "release-report/bytes/" + filename,
  added_at: "2026-06-15T09:00:00.000Z",
  size_bytes: report.byteLength,
};
const home = {
  kind: "document",
  id: "guide",
  title: "Release guide",
  plan: null,
  spec: false,
};
function installFiles(failFirst: boolean) {
  const row = {
    ...attachmentBrowseFixture(file, "text", { used_in: 1 }),
    home,
  };
  mockWindows("main");
  mockIPC(async (command, payload) => {
    const {
      id,
      search = "",
      fileType = "all",
    } = (payload ?? {}) as {
      id?: string;
      search?: string;
      fileType?: string;
    };

    switch (command) {
      case "current_work_attachments":
        return {
          groups: [{ plan: null, files: [row] }],
          current: 1,
          finished: 0,
          unused: 0,
          unused_size_bytes: 0,
        };
      case "attachment_browse_counts":
        return {
          all: 1,
          pictures: 0,
          pdfs: 0,
          reports: 0,
          text: 1,
          archives: 0,
          video: 0,
          quarantined: 0,
        };
      case "browse_attachments":
        return fileType === "all" || fileType === "text" ? [row] : [];
      case "attachment_home_set":
      case "attachment_contact_sheet":
        return [row];
      case "attachment_availability":
        return registeredFileAvailability(payload, [file.id]);
      case "search_files": {
        const names =
          (fileType === "all" || fileType === "text") &&
          filename.includes(search.toLowerCase())
            ? [row]
            : [];
        return { names, homes: [], names_count: names.length, work_count: 0 };
      }
      case "attachment_preview":
        return {
          attachment: file,
          home,
          status: "unsupported",
          media_type: null,
          message: null,
          can_open: false,
          text: {
            total_bytes: report.byteLength,
            shown_bytes: report.byteLength,
            partial: false,
          },
          usage: {
            total: 1,
            entries: [
              {
                kind: "document",
                owner: home.id,
                label: home.title,
                trashed: false,
              },
            ],
            legacy_drafts_pending: false,
          },
        };
      case "attachment_text":
        if (failFirst) {
          failFirst = false;
          throw new Error("The preview reader was interrupted.");
        }
        return report.slice();
      case "attachment_text_first_line":
        return 1;
      default:
        return bridgeDefault(command, id ? { id } : {});
    }
  });
  const stop = installWidthQueries(document.body);
  return () => {
    stop();
    clearMocks();
  };
}

function Files({ failFirst }: { failFirst: boolean }) {
  useLayoutEffect(() => installFiles(failFirst), [failFirst]);
  return (
    <TestReads key={String(failFirst)}>
      <div className="flex h-dvh min-w-0 flex-col bg-surface">
        <AttachmentLibrary />
      </div>
    </TestReads>
  );
}

const meta = {
  title: "Product Examples/Files",
  component: Files,
  tags: ["autodocs"],
  args: { failFirst: false },
  parameters: {
    layout: "fullscreen",
    docs: {
      story: { inline: false, height: "600px" },
      description: {
        component: [
          "Open the long weekly report with Enter. Narrow the pane to inspect how the name keeps its ending and use Back to Files to return. The list and text preview use a local fixture.",
          "**Required** — retain the complete accessible name and selection after a failed read. Search for `missing` to see a known empty result, then clear the search and open the report. **Default** — Retry reads the same file and leaves focus in its preview. **Flexible** — switch between the split and full-width preview on wider screens.",
          "[Files source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/attachments/AttachmentLibrary.tsx) · [Preview](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/attachments/AttachmentPreview.tsx) · [Filename fitting](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/attachments/FittedFilename.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof Files>;
export default meta;
type Story = StoryObj<typeof meta>;
export const LongFilename: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-files",
    "intent-preview-file",
    "intent-long-filename",
    "intent-file-preview",
  ],
};
/** Open the weekly report. The first read fails. Inspect Details, then choose Retry to display the same report. */
export const PreviewFailure: Story = {
  args: { failFirst: true },
  tags: [
    "canonical",
    "manifest",
    "intent-preview-failure",
    "intent-retry-file-preview",
    "intent-empty-file-search",
  ],
};
