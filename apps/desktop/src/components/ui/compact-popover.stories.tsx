import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { Check, Square } from "@/lib/icons";
import { Button } from "./button";
import {
  CompactPopoverContent,
  CompactPopoverGroup,
  CompactPopoverRow,
} from "./compact-popover";
import { Disclosure } from "./disclosure";
import { IconButton } from "./icon-button";
import { Popover, PopoverTrigger } from "./popover";
import { Spinner } from "./spinner";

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

const meta = {
  title: "Components/Overlays/CompactPopover",
  component: ReportExports,
  tags: ["autodocs"],
} satisfies Meta<typeof ReportExports>;
export default meta;
type Story = StoryObj<typeof meta>;

export const ReportExportsList: Story = {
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
