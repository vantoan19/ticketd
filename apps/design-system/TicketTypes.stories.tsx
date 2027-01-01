import type { Meta, StoryObj } from "@storybook/react-vite";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { useLayoutEffect } from "react";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TicketTypesPage } from "@/features/settings/pages/TicketTypesPage";
import type {
  SetupPreview,
  SetupRequest,
  TicketType,
} from "@/lib/api/ticket-types";
import { installWidthQueries } from "@/lib/width-queries";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";

const sample: TicketType[] = [
  {
    id: "bug",
    name: "Bug",
    icon: "bug",
    color: "red",
    about: "Something that worked and now doesn’t.",
    description:
      "## What happened\n\n## Steps to see it\n\n## What should happen\n\n## Done when\n\n- [ ] The original steps work on the fixed build",
    instructions:
      "Reproduce the reported behavior. Find the cause and verify the fix against the same steps.",
    agent_id: "folio",
    workflow_id: null,
  },
  {
    id: "feature",
    name: "Feature",
    icon: "sparkles",
    color: "purple",
    about: "Something new, or a change to how it works.",
    description: "",
    instructions: "",
    agent_id: null,
    workflow_id: null,
  },
  {
    id: "task",
    name: "Task",
    icon: "square_check",
    color: "teal",
    about: "A piece of work with a result you can check.",
    description: "",
    instructions: "",
    agent_id: null,
    workflow_id: null,
  },
  {
    id: "qa",
    name: "QA",
    icon: "clipboard_check",
    color: "orange",
    about: "Try a build and report what fails.",
    description: "",
    instructions: "",
    agent_id: null,
    workflow_id: null,
  },
  {
    id: "design",
    name: "Design",
    icon: "pen_tool",
    color: "green",
    about: "A screen or interaction for someone to accept.",
    description: "",
    instructions: "",
    agent_id: null,
    workflow_id: null,
  },
];

const folio = {
  id: "folio",
  name: "Folio",
  handle: "folio",
  handle_ambiguous: false,
  avatar: "",
  description: "",
  instructions: "",
  preferences: "",
  runs_with: { harness: "codex", model: null },
  advisers: [],
};

const sampleFields = ["Severity", "Environment", "Build"].map((name) => ({
  id: name.toLowerCase(),
  name,
  type: "text",
  workspace: true,
  on_cards: false,
  types: name === "Build" ? [] : ["bug"],
  tickets: 0,
  kept: 0,
}));

const conversionOffer = { group_name: "Type", ticket_count: 8, tag_count: 2 };
const conversionRows: NonNullable<SetupPreview["tag_conversion"]>["tags"] = [
  {
    tag_id: "bug-tag",
    name: "bug",
    ticket_count: 5,
    field_count: 1,
    automation_count: 1,
    keeps_chosen_type_count: 0,
    decision: { kind: "existing_type", type_id: "bug" },
  },
  {
    tag_id: "test-tag",
    name: "test",
    ticket_count: 3,
    field_count: 0,
    automation_count: 0,
    keeps_chosen_type_count: 1,
    decision: null,
  },
];

function Settings({
  firstType = false,
  offerConversion = false,
}: {
  firstType?: boolean;
  offerConversion?: boolean;
}) {
  useLayoutEffect(() => {
    let types = firstType ? [] : [...sample];
    let converted = false;
    const counts: Record<string, number> = firstType
      ? {}
      : {
          bug: 8,
          feature: 5,
          task: 5,
          qa: 3,
          design: 3,
        };
    let fields = firstType ? [] : [...sampleFields];
    const undo = new Map<
      string,
      { types: TicketType[]; fields: typeof fields; converted: boolean }
    >();
    function setup() {
      return { ticket_types: types };
    }
    mockIPC((command, payload) => {
      const { request, change } = (payload ?? {}) as {
        request?: SetupRequest;
        change?: string;
      };
      const operation = request?.changes[0];
      switch (command) {
        case "workflow_setup":
          return setup();
        case "workflow_counts":
          return {
            ticket_types: counts,
            ...(offerConversion &&
              !converted && { tag_conversion_offer: conversionOffer }),
          };
        case "preview_setup": {
          const choices =
            operation?.kind === "take_tags" ? operation.choices : null;
          return {
            basis: "preview",
            affected_tickets:
              operation?.kind === "delete_type"
                ? (counts[operation.id] ?? 0)
                : 0,
            older_devices: firstType
              ? [
                  {
                    id: "mac-mini",
                    name: "Mac mini",
                    code: "MM",
                    last_synced_at: null,
                    this: false,
                  },
                ]
              : [],
            inactive_devices: [],
            ...(choices && {
              tag_conversion: {
                offer: conversionOffer,
                ready: choices.length === conversionRows.length,
                tags: conversionRows.map((row) => ({
                  ...row,
                  decision:
                    choices.find(({ tag_id }) => tag_id === row.tag_id)
                      ?.decision ?? row.decision,
                })),
              },
            }),
          };
        }
        case "change_setup": {
          if (!operation) throw new Error("Choose a ticket type.");
          const id = crypto.randomUUID();
          undo.set(id, { types, fields, converted });
          if (
            operation.kind === "delete_type" ||
            operation.kind === "turn_type_back_into_tag"
          ) {
            types = types.filter((type) => type.id !== operation.id);
          } else if (operation.kind === "save_type") {
            if (
              operation.entries.name &&
              types.some(
                (type) =>
                  type.id !== operation.id &&
                  type.name.toLowerCase() ===
                    operation.entries.name?.toLowerCase(),
              )
            ) {
              throw {
                code: "ticket_type",
                message: "A ticket type already has that name.",
              };
            }
            if (operation.id) {
              types = types.map((type) =>
                type.id === operation.id
                  ? { ...type, ...operation.entries }
                  : type,
              );
            } else if (operation.entries.name) {
              types = [
                ...types,
                {
                  id,
                  name: operation.entries.name,
                  color: "neutral",
                  icon: "",
                  about: "",
                  description: "",
                  instructions: "",
                  agent_id: null,
                  workflow_id: null,
                },
              ];
            }
          } else if (operation.kind === "take_tags") {
            for (const { tag_id, decision } of operation.choices) {
              const row = conversionRows.find((row) => row.tag_id === tag_id);
              if (!row) continue;
              if (decision.kind === "new_type") {
                types = [
                  ...types,
                  {
                    id: tag_id,
                    name: decision.name,
                    color: "neutral",
                    icon: "",
                    about: "",
                    description: "",
                    instructions: "",
                    agent_id: null,
                    workflow_id: null,
                    took_tags: [row.name],
                  },
                ];
              } else if (decision.kind === "existing_type") {
                types = types.map((type) =>
                  type.id === decision.type_id
                    ? {
                        ...type,
                        took_tags: [...(type.took_tags ?? []), row.name],
                      }
                    : type,
                );
              }
            }
            converted = true;
          } else if (operation.kind === "set_type_fields") {
            fields = fields.map((field) => ({
              ...field,
              types: [
                ...field.types.filter((id) => id !== operation.id),
                ...(operation.field_ids.includes(field.id)
                  ? [operation.id]
                  : []),
              ],
            }));
          }
          return {
            kind: "applied",
            change: id,
            setup: setup(),
            affected_tickets: 0,
          };
        }
        case "undo_setup": {
          const previous = change ? undo.get(change) : undefined;
          if (previous) ({ types, fields, converted } = previous);
          return { setup: setup(), restored_tickets: 0, skipped_tickets: [] };
        }
        case "agent_list":
          return firstType ? [] : [folio];
        case "workspace_fields":
          return fields;
        default:
          return bridgeDefault(command);
      }
    });
    const stop = installWidthQueries(document.body);
    return () => {
      stop();
      clearMocks();
    };
  }, [firstType, offerConversion]);

  return (
    <TestReads key={`${firstType}:${offerConversion}`}>
      <div className="relative flex h-dvh flex-col bg-surface">
        <StatusLineRegion>
          <div className="settings-page">
            <TicketTypesPage />
          </div>
        </StatusLineRegion>
      </div>
    </TestReads>
  );
}

const meta = {
  title: "Product Examples/Ticket types",
  component: Settings,
  tags: ["autodocs"],
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof Settings>;
export default meta;

type Story = StoryObj<typeof meta>;

export const ManageTicketTypes: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-settings-ticket-types",
    "intent-edit-ticket-type",
    "intent-undo-ticket-type",
    "source:apps/desktop/src/features/settings/pages/TicketTypesPage.tsx",
    "check:apps/desktop/src/features/settings/pages/TicketTypesPage.test.tsx",
  ],
  parameters: {
    docs: {
      description: {
        story:
          "Open a type to edit what its new tickets start with, which fields it asks for, the default Agent, and its name and appearance. Use the type’s menu to review the impact before deleting. Undo restores the change for ten seconds.",
      },
    },
  },
};

export const FirstTicketType: Story = {
  args: { firstType: true },
  tags: [
    "canonical",
    "manifest",
    "intent-create-ticket-type",
    "intent-older-computer-warning",
    "source:apps/desktop/src/features/settings/pages/TicketTypesPage.tsx",
    "check:apps/desktop/src/features/settings/pages/TicketTypesPage.test.tsx",
  ],
  parameters: {
    docs: {
      description: {
        story:
          "Use New type to make the first ticket type. A warning names the computer that needs an update. Create type again to continue, or cancel to leave the Workspace as it was.",
      },
    },
  },
};

export const ConvertTypeTags: Story = {
  args: { offerConversion: true },
  tags: [
    "canonical",
    "manifest",
    "intent-convert-type-tags",
    "intent-review-tag-migration",
    "source:apps/desktop/src/features/settings/pages/TagConversionOffer.tsx",
    "check:apps/desktop/src/features/settings/pages/TicketTypesPage.test.tsx",
  ],
  parameters: {
    docs: {
      description: {
        story:
          "Review what each Type tag becomes. Choose an existing type, name a new one, or leave the tag as it is. Apply the reviewed changes together and use Undo to bring back the offer.",
      },
    },
  },
};
