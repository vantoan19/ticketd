import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { DesktopIcon } from "./desktop-icon";
import { IconButton } from "./icon-button";
import { CopyButton } from "./copy-button";
import { RevealButton } from "./reveal-button";

function ReportActions({
  disabled,
  size,
  caption,
}: {
  disabled: boolean;
  size:
    | "icon"
    | "icon-sm"
    | "icon-xs"
    | "icon-card"
    | "icon-compact"
    | "icon-quiet"
    | "icon-row-action"
    | "icon-lg";
  caption: boolean;
}) {
  const [pinned, setPinned] = useState(false);
  return (
    <div className="flex max-w-full flex-wrap items-center gap-2">
      <span>Review.md</span>
      <IconButton
        label="Pin report"
        size={size}
        disabled={disabled}
        aria-pressed={pinned}
        onClick={() => setPinned(!pinned)}
      >
        <DesktopIcon name="Pin" />
      </IconButton>
      <CopyButton
        label="Copy filename"
        text="Review.md"
        size={size}
        disabled={disabled}
        {...(caption && { caption: "Copy filename" })}
      />
      <RevealButton
        disabled
        path="Review.md"
        display={caption ? "button" : "icon"}
      />
    </div>
  );
}

const meta = {
  title: "Components/Icon actions",
  component: ReportActions,
  subcomponents: { IconButton, CopyButton, RevealButton },
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Name the action in the tooltip and accessible label. Tab to the pin and press Space or Enter to toggle it. Copy writes the sample filename to the clipboard. Showing the file is disabled because this preview has no desktop file. Use a text Button for unfamiliar actions. [IconButton source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/icon-button.tsx) · [Export example](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/settings/pages/ExportSection.tsx)",
      },
    },
  },
  args: { disabled: false, size: "icon-compact", caption: false },
  argTypes: {
    size: {
      control: "select",
      options: [
        "icon",
        "icon-sm",
        "icon-xs",
        "icon-card",
        "icon-compact",
        "icon-quiet",
        "icon-row-action",
        "icon-lg",
      ],
    },
  },
} satisfies Meta<typeof ReportActions>;

export default meta;
type Story = StoryObj<typeof meta>;
export const FileActions: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-icon-button",
    "intent-copy-button",
    "intent-reveal-button",
    "intent-copy-filename",
    "intent-pin-report",
  ],
};
export const WithCaptions: Story = { args: { caption: true } };

export const DisabledWithTooltip: Story = {
  tags: ["canonical", "manifest", "intent-disabled-icon-button"],
  render: () => (
    <IconButton
      label="Send"
      shortcut="Enter"
      size="icon-compact"
      tooltipWhenDisabled
      disabled
    >
      <DesktopIcon name="ArrowUp" />
    </IconButton>
  ),
};
