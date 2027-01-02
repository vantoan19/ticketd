import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { DesktopIcon } from "./desktop-icon";
import { Button } from "./button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuCheckboxItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSub,
  DropdownMenuSubTrigger,
  DropdownMenuSubContent,
  DropdownMenuTrigger,
  DropdownMenuItem,
  DropdownMenuSeparator,
} from "./dropdown-menu";

function ReportMenu({
  align,
  locked,
  showOptions,
  segmentCorners,
}: {
  align: "start" | "center" | "end";
  locked: boolean;
  showOptions: boolean;
  /** Use the tighter row corners of compact Design menus. */
  segmentCorners: boolean;
}) {
  const [totals, setTotals] = useState(false);
  const [sort, setSort] = useState("Most recent");
  const [outcome, setOutcome] = useState("");
  return (
    <div className="grid justify-items-center gap-2">
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button variant="outline" size="sm">
            Report actions
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent
          align={align}
          indicators={showOptions}
          {...(segmentCorners && { rowRadius: "segment" })}
        >
          <DropdownMenuItem onSelect={() => setOutcome("Report pinned")}>
            <DesktopIcon name="Pin" size={14} />
            Pin report
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => setOutcome("Copy created")}>
            <DesktopIcon name="Copy" size={14} />
            Duplicate report
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          {showOptions && (
            <DropdownMenuGroup aria-label="View">
              <DropdownMenuLabel>View</DropdownMenuLabel>
              <DropdownMenuCheckboxItem
                checked={totals}
                onCheckedChange={(checked) => setTotals(checked === true)}
              >
                Show totals
              </DropdownMenuCheckboxItem>
              <DropdownMenuSub narrowBackLabel="Sort rows">
                <DropdownMenuSubTrigger>Sort rows</DropdownMenuSubTrigger>
                <DropdownMenuSubContent>
                  <DropdownMenuRadioGroup
                    aria-label="Sort rows"
                    value={sort}
                    onValueChange={(value) => {
                      setSort(value);
                      setOutcome(value);
                    }}
                  >
                    <DropdownMenuRadioItem value="Most recent">
                      Most recent
                    </DropdownMenuRadioItem>
                    <DropdownMenuRadioItem value="By title">
                      By title
                    </DropdownMenuRadioItem>
                  </DropdownMenuRadioGroup>
                </DropdownMenuSubContent>
              </DropdownMenuSub>
              <DropdownMenuSeparator />
            </DropdownMenuGroup>
          )}
          <DropdownMenuItem
            disabled={locked}
            reason={locked ? "Only the owner can remove this report." : null}
            variant="destructive"
            onSelect={() => setOutcome("Moved to Trash")}
          >
            <DesktopIcon name="Trash2" size={14} />
            Move to Trash
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <span role="status">{outcome}</span>
    </div>
  );
}

const meta = {
  title: "Components/Overlays/DropdownMenu",
  component: ReportMenu,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component: [
          "Group related actions in a menu. Place destructive actions last and describe why a row is unavailable.",
          "Enter opens the menu. Use arrow keys to move between enabled items, Enter to choose and Escape to return to the trigger. Give a lone action its own Button. Use a Popover for fields.",
          "Right Arrow opens Sort rows. Escape returns to Sort rows, then Escape again returns to Report actions. Enter commits a choice.",
          "Set narrowBackLabel for destination menus that need a full panel. In narrow windows or when the side panel would be too small, activate Sort rows to replace the parent menu. Back restores focus to Sort rows.",
          "[DropdownMenu source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/dropdown-menu.tsx) · [Production example](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/projects/Projects.tsx)",
        ].join("\n\n"),
      },
    },
  },
  args: {
    align: "end",
    locked: true,
    showOptions: true,
    segmentCorners: false,
  },
  argTypes: {
    align: { control: "inline-radio", options: ["start", "center", "end"] },
  },
} satisfies Meta<typeof ReportMenu>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Actions: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-dropdown-menu",
    "intent-action-menu",
    "intent-submenu",
    "intent-checkbox-menu",
    "intent-disabled-menu-item",
  ],
};
export const Owner: Story = { args: { locked: false, align: "start" } };
