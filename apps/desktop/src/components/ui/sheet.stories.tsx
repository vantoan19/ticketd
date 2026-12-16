import type { Meta, StoryObj } from "@storybook/react-vite";
import { Button } from "./button";
import {
  Sheet,
  SheetTrigger,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetDescription,
} from "./sheet";

function ReportDetails({
  side,
}: {
  side: "top" | "bottom" | "right" | "left";
}) {
  return (
    <Sheet>
      <div className="flex w-96 max-w-full flex-wrap items-center justify-between gap-3 text-sm">
        <span className="font-medium">Weekly release notes</span>
        <SheetTrigger asChild>
          <Button variant="outline" size="sm">
            Open details
          </Button>
        </SheetTrigger>
      </div>
      <SheetContent side={side}>
        <SheetHeader>
          <SheetTitle>Report details</SheetTitle>
          <SheetDescription>Weekly release notes</SheetDescription>
        </SheetHeader>
        <dl className="grid grid-cols-2 gap-2 px-4 pb-4">
          <dt>Owner</dt>
          <dd>Design team</dd>
          <dt>Visibility</dt>
          <dd>Workspace</dd>
        </dl>
      </SheetContent>
    </Sheet>
  );
}

const meta = {
  title: "Components/Overlays/Sheet",
  component: ReportDetails,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component: [
          "Open related information at a pane edge while preserving the context behind it. Use a descriptive title and a short summary.",
          "The close control receives focus here. Tab stays within the sheet. Escape returns to the trigger. Use a small DialogShell for a single confirmation and avoid stacking editors.",
          "[Sheet source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/sheet.tsx) · [Production example](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/automations/AutomationEditor.tsx)",
        ].join("\n\n"),
      },
    },
  },
  args: { side: "right" },
  argTypes: {
    side: {
      control: "inline-radio",
      options: ["top", "right", "bottom", "left"],
    },
  },
} satisfies Meta<typeof ReportDetails>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Inspect: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-sheet",
    "intent-side-panel",
    "intent-view-details",
  ],
};
export const Bottom: Story = { args: { side: "bottom" } };
