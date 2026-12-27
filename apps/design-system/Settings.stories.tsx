import type { Meta, StoryObj } from "@storybook/react-vite";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { useLayoutEffect } from "react";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TagsPage } from "@/features/settings/pages/TagsPage";
import { TestReads } from "@/lib/workspace-reads/testing";
import { installWidthQueries } from "@/lib/width-queries";
import { bridgeDefault } from "@/test/bridge-defaults";

function installGroups(failFirst: boolean) {
  const groups: { id: string; name: string }[] = [];
  const tags: { id: string; name: string; group_id: string }[] = [];
  mockWindows("main");
  mockIPC(async (command, payload) => {
    const { change, groupId, name } = (payload ?? {}) as {
      change?: {
        destination: { name: string; new_tags?: string[] };
        tags: { id: string }[];
      };
      groupId?: string;
      name?: string;
    };
    switch (command) {
      case "ticket_tag_vocabulary":
        return { groups: [...groups], tags: [...tags], read_only: false };
      case "preview_ticket_tag_move":
        return {
          destination_name: change?.destination.name,
          affected_tickets: 0,
          basis: "preview",
          conflicts: [],
        };
      case "apply_ticket_tag_move": {
        const title = change?.destination.name;
        if (!title) throw new Error("Enter a group name.");
        if (
          failFirst ||
          groups.some(
            (group) => group.name.toLowerCase() === title.toLowerCase(),
          )
        ) {
          failFirst = false;
          throw {
            code: "conflict",
            message: "This group name is already in use. Choose another name.",
          };
        }
        const id = "group-" + (groups.length + 1);
        groups.push({ id, name: title });
        for (const tag of change?.destination.new_tags ?? [])
          tags.push({
            id: "tag-" + (tags.length + 1),
            name: tag,
            group_id: id,
          });
        for (const tag of tags)
          if (change?.tags.some((item) => item.id === tag.id))
            tag.group_id = id;
        return {
          destination_name: title,
          affected_tickets: 0,
          changed_tickets: 0,
        };
      }
      case "rename_ticket_tag_group": {
        const group = groups.find((item) => item.id === groupId);
        if (group && name) group.name = name;
        return;
      }
      default:
        return bridgeDefault(command);
    }
  });
  const stop = installWidthQueries(document.body);
  return () => {
    stop();
    clearMocks();
  };
}

function Settings({ failFirst }: { failFirst: boolean }) {
  useLayoutEffect(() => installGroups(failFirst), [failFirst]);
  return (
    <TestReads key={String(failFirst)}>
      <div className="relative flex h-dvh flex-col bg-surface">
        <StatusLineRegion>
          <div className="settings-page">
            <TagsPage />
          </div>
        </StatusLineRegion>
      </div>
    </TestReads>
  );
}

const meta = {
  title: "Product Examples/Settings",
  component: Settings,
  tags: ["autodocs"],
  args: { failFirst: false },
  parameters: {
    layout: "fullscreen",
    docs: {
      story: { inline: false, height: "600px" },
      description: {
        component: [
          "Choose New group on the Tags page. Try the reserved name Status, then enter Category and create the group. All reads and writes stay within this preview. Remount the story to reset it.",
          "**Required** — validate before saving and keep a rejected draft editable. **Default** — display the saved group in Settings after the write succeeds. **Flexible** — Escape cancels without creating a group.",
          "[Tags page](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/settings/pages/TagsPage.tsx) · [Group form](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/settings/tags/TicketTagGroupEditDialog.tsx) · [Inline settings](./?path=/story/interaction-patterns-record-settings--inline)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof Settings>;
export default meta;
type Story = StoryObj<typeof meta>;
export const CreateGroup: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-settings",
    "intent-edit-settings",
    "intent-settings-form",
    "intent-create-tag-group",
  ],
};
/** The first submission simulates a naming conflict. Change the retained name and submit again to recover. */
export const SaveFailure: Story = {
  args: { failFirst: true },
  tags: [
    "canonical",
    "manifest",
    "intent-settings-save-failure",
    "intent-recover-settings",
  ],
};
