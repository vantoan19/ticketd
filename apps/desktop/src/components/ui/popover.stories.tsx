import { useExampleDialog } from "../../../../design-system/use-example-dialog";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useId, useState } from "react";
import { Button } from "./button";
import { Input } from "./input";
import { FieldError } from "./field";
import { Label } from "./label";
import { OverlayBoundary } from "./overlay-boundary";
import {
  Popover,
  PopoverTrigger,
  PopoverContent,
  PopoverBody,
} from "./popover";
import { PopoverFooter } from "./popover-footer";

function LabelEditor({
  side,
  align,
}: {
  side: "top" | "right" | "bottom" | "left";
  align: "start" | "center" | "end";
}) {
  const id = useId();
  const errorId = useId();
  const { dialog, close } = useExampleDialog();
  const [label, setLabel] = useState("Draft");
  const [draft, setDraft] = useState(label);
  const invalid = !draft.trim();
  return (
    <div className="flex flex-col items-center gap-2">
      <span role="status">{label}</span>
      <Popover open={dialog.open} onOpenChange={dialog.onOpenChange}>
        <PopoverTrigger asChild>
          <Button variant="outline" size="sm">
            Edit label
          </Button>
        </PopoverTrigger>
        <PopoverContent
          onCloseAutoFocus={dialog.onExitComplete}
          side={side}
          align={align}
          variant="form-footer"
          aria-label="Edit label"
        >
          <form
            onSubmit={(e) => {
              e.preventDefault();
              if (draft.trim()) {
                close(() => {
                  setLabel(draft.trim());
                  setDraft(draft.trim());
                });
              }
            }}
          >
            <PopoverBody>
              <div className="grid gap-2">
                <Label htmlFor={id}>Label</Label>
                <Input
                  id={id}
                  aria-invalid={invalid}
                  aria-describedby={invalid ? errorId : undefined}
                  value={draft}
                  onChange={(e) => setDraft(e.target.value)}
                />
                {invalid && (
                  <FieldError id={errorId}>Enter a label.</FieldError>
                )}
              </div>
            </PopoverBody>
            <PopoverFooter
              trailing={
                <>
                  <Button
                    size="compact"
                    variant="ghost"
                    type="button"
                    onClick={() => close(() => setDraft(label))}
                  >
                    Cancel
                  </Button>
                  <Button size="compact" type="submit" disabled={invalid}>
                    Apply
                  </Button>
                </>
              }
            />
          </form>
        </PopoverContent>
      </Popover>
    </div>
  );
}

const meta = {
  title: "Components/Overlays/Popover",
  component: LabelEditor,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component: [
          "Keep a short edit beside its trigger. Use side and align to choose placement. Radix can flip the panel when space runs out.",
          "Enter applies the label. Escape returns focus and retains the draft. Cancel discards the draft. Keep PopoverBody and PopoverFooter siblings so the divider reaches both edges. Use DropdownMenu for a list of actions.",
          "[Popover source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/popover.tsx) · [Production example](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/sync-status/SyncStatusPopup.tsx)",
        ].join("\n\n"),
      },
    },
  },
  args: { side: "bottom", align: "start" },
  argTypes: {
    side: {
      control: "inline-radio",
      options: ["top", "right", "bottom", "left"],
    },
    align: { control: "inline-radio", options: ["start", "center", "end"] },
  },
} satisfies Meta<typeof LabelEditor>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Placement: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-popover",
    "intent-popover-footer",
    "intent-anchored-form",
    "intent-inline-edit",
  ],
};
export const Above: Story = { args: { side: "top", align: "end" } };

function PaneEdge(args: React.ComponentProps<typeof LabelEditor>) {
  const [pane, setPane] = useState<HTMLDivElement | null>(null);
  return (
    <div
      ref={setPane}
      className="grid h-64 w-64 max-w-full content-end border p-5"
    >
      <OverlayBoundary element={pane}>
        <LabelEditor {...args} />
      </OverlayBoundary>
    </div>
  );
}

/** The edit flips above its trigger and shrinks to fit a narrow pane. */
export const AtPaneEdge: Story = { render: (args) => <PaneEdge {...args} /> };
