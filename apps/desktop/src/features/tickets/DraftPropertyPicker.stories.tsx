import type { Meta, StoryObj } from "@storybook/react-vite";
import { Folder } from "lucide-react";
import { useState } from "react";
import { DraftPropertyPicker } from "./DraftPropertyPicker";

const projects = [
  { value: "desktop", label: "Desktop" },
  { value: "mobile", label: "Mobile" },
  { value: "", label: "No project" },
];

function ProjectField({ disabled }: { disabled: boolean }) {
  const [project, setProject] = useState("");
  const display = project
    ? projects.find((item) => item.value === project)?.label
    : "";
  return (
    <DraftPropertyPicker
      label="Project"
      display={display ?? ""}
      icon={<Folder aria-hidden="true" />}
      selected={project}
      options={projects}
      disabled={disabled}
      onSelect={setProject}
    />
  );
}

const meta = {
  title: "Product Components/Project picker",
  component: ProjectField,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Use DraftPropertyPicker to assign a single Project before a ticket is saved. For a saved ticket, use TicketCommandPicker so Undo and safeguards stay available. Type **mob** and press Enter to select Mobile. Choose No project to clear the field or press Escape to cancel. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/DraftPropertyPicker.tsx) · [Picker checks](https://github.com/vantoan19/ticketd/blob/main/apps/design-system/RecordPickers.test.tsx)",
      },
    },
  },
  args: { disabled: false },
} satisfies Meta<typeof ProjectField>;
export default meta;
export const Project: StoryObj<typeof meta> = {
  tags: [
    "canonical",
    "manifest",
    "intent-project-picker",
    "intent-draft-property-picker",
    "intent-choose-a-project",
  ],
};
