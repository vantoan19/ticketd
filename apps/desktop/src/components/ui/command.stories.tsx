import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { Button } from "./button";
import {
  CommandDialog,
  CommandInput,
  CommandList,
  CommandEmpty,
  CommandGroup,
  CommandItem,
} from "./command";

function ReportCommands({
  placeholder,
  escapeHint,
}: {
  placeholder: string;
  escapeHint: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [selection, setSelection] = useState("");
  return (
    <div className="grid justify-items-center gap-2">
      <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
        Find a command
      </Button>
      <span role="status">{selection}</span>
      <CommandDialog
        title="Report commands"
        showCloseButton={false}
        description="Find an action for this report."
        open={open}
        onOpenChange={setOpen}
      >
        <CommandInput
          placeholder={placeholder}
          aria-label="Search commands"
          escapeHint={escapeHint}
        />
        <CommandList>
          <CommandEmpty>No matching commands</CommandEmpty>
          <CommandGroup heading="Report actions">
            {["Open report", "Pin report", "Archive report"].map((action) => (
              <CommandItem
                key={action}
                value={action}
                onSelect={() => {
                  setSelection(action);
                  setOpen(false);
                }}
              >
                {action}
              </CommandItem>
            ))}
          </CommandGroup>
        </CommandList>
      </CommandDialog>
    </div>
  );
}

const meta = {
  title: "Components/Overlays/Command",
  component: ReportCommands,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component: [
          "Use CommandDialog for a centered Search surface with independently scrolling results. Provide a named search input and a clear empty message.",
          "Type to filter, move with arrow keys and press Enter to run the active option. Escape dismisses the palette and restores the opener. Use a DropdownMenu for a few related actions.",
          "[Command source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/command.tsx) · [Production example](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/app/CommandPalette.tsx)",
        ].join("\n\n"),
      },
    },
  },
  args: { placeholder: "Search commands…", escapeHint: true },
  argTypes: {},
} satisfies Meta<typeof ReportCommands>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Search: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-command",
    "intent-command-palette",
    "intent-search-actions",
  ],
};
