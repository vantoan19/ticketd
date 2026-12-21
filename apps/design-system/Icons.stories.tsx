import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Icon } from "@/components/ui/icon";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";

function IconSamples() {
  return (
    <div className="grid gap-4">
      <dl className="grid gap-2 text-sm">
        {(
          [
            [14, "Compact metadata"],
            [16, "Navigation"],
            [20, "Standalone action"],
          ] as const
        ).map(([size, context]) => (
          <div key={size} className="flex items-center gap-3">
            <dt className="flex-1">
              {size} px · {context}
            </dt>
            <dd className="flex items-center gap-3">
              <Icon name="Search" size={size} label="Search" />
              <Icon name="File" size={size} label="File" />
            </dd>
          </div>
        ))}
      </dl>
      <Popover>
        <PopoverTrigger asChild>
          <IconButton
            label="File details"
            size="icon"
            className="justify-self-start pointer-coarse:min-h-11 pointer-coarse:min-w-11"
          >
            <Icon name="FileText" size={20} />
          </IconButton>
        </PopoverTrigger>
        <PopoverContent aria-label="File details">
          Review.md · Markdown
        </PopoverContent>
      </Popover>
    </div>
  );
}

const meta = {
  title: "Components/Icons",
  component: IconSamples,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Use the 16 px default for navigation, 14 px for compact metadata and 20 px for standalone actions. Leave the icon decorative when its control already has an accessible name. Tab to File details and press Enter to open it. Escape returns focus. [Icon source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/icon.tsx) · [Icon guidance](https://github.com/vantoan19/ticketd/blob/main/docs/design/foundations.md#spacing-sizing-icons-and-tooltips)",
      },
    },
  },
} satisfies Meta<typeof IconSamples>;
export default meta;

export const SizesAndNames: StoryObj<typeof meta> = {
  tags: ["canonical", "manifest", "intent-icon"],
  play: async ({ canvasElement }) => {
    const trigger = within(canvasElement).getByRole("button", {
      name: "File details",
    });
    await userEvent.tab();
    await expect(trigger).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    await expect(trigger).toHaveAttribute("aria-expanded", "true");
    await userEvent.keyboard("{Escape}");
    await expect(trigger).toHaveAttribute("aria-expanded", "false");
    await waitFor(() => expect(trigger).toHaveFocus());
  },
};
