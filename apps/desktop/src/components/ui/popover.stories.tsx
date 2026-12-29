import { useExampleDialog } from "../../../../design-system/use-example-dialog";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useId, useState } from "react";
import { Button } from "./button";
import {
  CompactPopoverContent,
  CompactPopoverGroup,
  CompactPopoverRow,
} from "./compact-popover";
import { Disclosure } from "./disclosure";
import { IconButton } from "./icon-button";
import { Spinner } from "./spinner";
import { Check, Square } from "@/lib/icons";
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

function ReportExports() {
  const [result, setResult] = useState("");
  const [running, setRunning] = useState(true);
  return (
    <div className="grid h-96 content-end justify-items-start gap-2">
      <span role="status">{result}</span>
      <Popover>
        <PopoverTrigger asChild>
          <Button variant="outline" size="compact">
            Report exports
          </Button>
        </PopoverTrigger>
        <CompactPopoverContent aria-label="Report exports">
          {running && (
            <CompactPopoverGroup label="Working">
              <CompactPopoverRow
                icon={<Spinner size={12} />}
                title="Quarterly review"
                detail="Combining the public summary, usage reports and notes into a single PDF"
                meta="12s"
                onOpen={() => setResult("Opened Quarterly review")}
                trailing={
                  <IconButton
                    label="Stop Quarterly review"
                    size="icon-row-action"
                    onClick={() => {
                      setRunning(false);
                      setResult("Stopped Quarterly review");
                    }}
                  >
                    <Square aria-hidden />
                  </IconButton>
                }
              />
            </CompactPopoverGroup>
          )}
          <Disclosure variant="compact-list" label="15 finished">
            <CompactPopoverGroup label="Finished">
              {Array.from({ length: 15 }, (_, index) => {
                const title = `Report ${index + 1}`;
                return (
                  <CompactPopoverRow
                    icon={<Check size={12} aria-hidden />}
                    key={title}
                    title={title}
                    onOpen={() => setResult(`Opened ${title}`)}
                  />
                );
              })}
            </CompactPopoverGroup>
          </Disclosure>
        </CompactPopoverContent>
      </Popover>
    </div>
  );
}

export const CompactActivity: Story = {
  render: () => <ReportExports />,
  tags: [
    "canonical",
    "manifest",
    "intent-compact-activity",
    "intent-grouped-rows",
    "intent-stop-one",
  ],
  parameters: {
    docs: {
      description: {
        story:
          "Use compact rows to inspect ongoing work and expose a separate Stop control. Arrow keys move among primary rows, including from Stop. Expand finished work to exercise the scroll cap. Hover or keyboard-focus a clipped row to read its full contents.",
      },
    },
  },
};
