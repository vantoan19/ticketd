import type { Meta, StoryObj } from "@storybook/react-vite";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { useLayoutEffect } from "react";
import { Documents } from "@/features/documents/Documents";
import type { Document } from "@/features/documents/api";
import { TestReads } from "@/lib/workspace-reads/testing";
import { installWidthQueries } from "@/lib/width-queries";
import { bridgeDefault } from "@/test/bridge-defaults";
import { releaseGuide } from "./release-guide";

function installDocuments() {
  const stamp = "2026-06-15T09:00:00.000Z";
  const records: Document[] = [
    {
      id: "guide",
      title: "Release guide",
      body: releaseGuide,
      created_at: stamp,
      updated_at: stamp,
      trashed: false,
    },
    {
      id: "handoff",
      title: "Review notes",
      body: "The desktop build is ready for a second review. Check the keyboard path before signing off.",
      created_at: stamp,
      updated_at: stamp,
      trashed: false,
    },
  ];
  const pinned = new Set<string>();
  const rows = () =>
    records.map((record) => ({
      id: record.id,
      heading: record.title || record.body.split("\n")[0],
      updated_at: record.updated_at,
      pinned: pinned.has(record.id),
      plans: [],
      tickets: [],
      tags: [],
    }));
  mockWindows("main");
  mockIPC((command, payload) => {
    const {
      id,
      query = "",
      title,
      titleChanged,
      body,
      summary,
      pinned: pin,
    } = (payload ?? {}) as {
      id?: string;
      query?: string;
      title?: string | null;
      titleChanged?: boolean;
      body?: string | null;
      summary?: string;
      pinned?: boolean;
    };
    const record = records.find((item) => item.id === id);
    switch (command) {
      case "current_work_documents":
        return {
          groups: [{ plan: null, documents: rows() }],
          finished: 0,
          unlinked: 0,
          trashed: 0,
        };
      case "recent_documents":
      case "all_documents":
        return rows();
      case "documents_by_title":
        return rows().sort((a, b) =>
          (a.heading ?? "").localeCompare(b.heading ?? ""),
        );
      case "pinned_documents":
        return rows().filter((item) => item.pinned);
      case "search_documents":
        return rows().filter((item) =>
          item.heading?.toLowerCase().includes(query.toLowerCase()),
        );
      case "document_row":
        return rows().find((item) => item.id === id);
      case "document_tags":
        return [];
      case "document_version":
        return [record?.updated_at, false];
      case "open_document":
      case "show_document":
        return record;
      case "set_document_pin":
        if (id) {
          if (pin) pinned.add(id);
          else pinned.delete(id);
        }
        return;
      case "save_document": {
        if (!record) throw new Error("Unknown catalog Document");
        if (titleChanged) record.title = title ?? null;
        if (body != null) record.body = body;
        if (summary !== undefined) record.summary = summary;
        record.updated_at = new Date(
          Date.parse(record.updated_at) + 1000,
        ).toISOString();
        return record;
      }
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

function ReleaseDocuments() {
  useLayoutEffect(installDocuments, []);
  return (
    <TestReads>
      <div className="context-view-wrapper flex h-dvh flex-col bg-surface">
        <Documents
          active
          capture={false}
          currentTicket={null}
          target={null}
          onCaptureClose={() => {}}
          onOpenTicket={() => {}}
          onOpenPlan={() => {}}
        />
      </div>
    </TestReads>
  );
}

const meta = {
  title: "Product Examples/Documents",
  component: ReleaseDocuments,
  tags: ["autodocs"],
  parameters: {
    layout: "fullscreen",
    docs: {
      story: { inline: false, height: "560px" },
      description: {
        component: [
          "Open **Release guide** and follow its headings to Handoff. Choose Edit, change the title and switch between the full-width reader and the Documents list while editing. Choose Done and press Escape from the reader to see the saved title in the list.",
          "Keep the same draft as the panes change. In a narrow window, use Back to Documents to return. Edits live only in this example. Remount it to reset the records.",
          "[Documents source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/documents/Documents.tsx) · [Editor](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/documents/DocumentEditor.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof ReleaseDocuments>;
export default meta;
export const ReleaseGuide: StoryObj<typeof meta> = {
  tags: [
    "canonical",
    "manifest",
    "intent-documents",
    "intent-document-reader",
    "intent-edit-document",
    "intent-draft-continuity",
  ],
};
