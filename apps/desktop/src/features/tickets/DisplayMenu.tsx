import { useContext } from "react";
import { Columns3, List } from "@/lib/icons";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { PaneHeaderButton } from "@/components/ui/list-header";
import {
  Popover,
  PopoverContent,
  PopoverFooter,
  PopoverFooterRow,
  PopoverTitle,
  PopoverTrigger,
} from "@/components/ui/popover";
import { WorkflowNavigation } from "@/features/workflow/navigation";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { setPreference, usePreferences } from "@/lib/preferences";
import type { ProjectField } from "@/lib/api/client";
import { OnCards } from "./OnCards";
import "./display-menu.css";

/**
 * How the ticket list looks: Layout (List or Board) and Rows (One line or
 * Detailed). Both choices are remembered on this computer like every preference.
 */
export function DisplayMenu({
  onError,
  rowsOnly = false,
  project,
  fields,
}: {
  onError: (message: string) => void;
  /** Plans and Trash take their layout elsewhere; only Rows applies there. */
  rowsOnly?: boolean;
  /** The one Project on show, whose workflow the menu can open. */
  project?: string | undefined;
  /** Its fields, for the Board's cards to choose from. */
  fields?: readonly ProjectField[] | undefined;
}) {
  const { ticketLayout, ticketRows } = usePreferences();
  const openWorkflow = useContext(WorkflowNavigation);
  // Where the menu also picks the layout, its button names the one in use.
  const layout = ticketLayout === "board" ? "Board" : "List";
  return (
    <Popover>
      <PopoverTrigger asChild>
        {rowsOnly ? (
          <PaneHeaderButton
            data-display-options=""
            icon={<DesktopIcon name="SlidersHorizontal" size={15} />}
            label="Display"
          />
        ) : (
          <PaneHeaderButton
            data-view-picker=""
            icon={
              <DesktopIcon
                name={ticketLayout === "board" ? "Columns3" : "List"}
              />
            }
            label={layout}
            aria-label={`Display: ${layout}`}
          >
            <DesktopIcon name="ChevronDown" size={13} />
          </PaneHeaderButton>
        )}
      </PopoverTrigger>
      <PopoverContent align="end" aria-label="Display">
        <PopoverTitle>Display</PopoverTitle>
        <div className="display-menu">
          {!rowsOnly && (
            <>
              <span id="display-layout">Layout</span>
              <SegmentedControl
                compact
                aria-labelledby="display-layout"
                value={ticketLayout}
                onValueChange={(value) => {
                  if (!setPreference("ticketLayout", value))
                    onError(
                      "Couldn't remember the ticket layout. This window can't store preferences right now.",
                    );
                }}
                options={[
                  { value: "list", label: "List", icon: <List /> },
                  { value: "board", label: "Board", icon: <Columns3 /> },
                ]}
              />
            </>
          )}
          {!rowsOnly &&
            ticketLayout === "board" &&
            project &&
            !!fields?.length && (
              <OnCards project={project} fields={fields} onError={onError} />
            )}
          <span id="display-rows">Rows</span>
          <SegmentedControl
            compact
            aria-labelledby="display-rows"
            value={ticketRows}
            onValueChange={(value) => {
              if (!setPreference("ticketRows", value))
                onError(
                  "Couldn't remember the row style. This window can't store preferences right now.",
                );
            }}
            options={[
              { value: "simple", label: "One line" },
              { value: "detailed", label: "Detailed" },
            ]}
          />
        </div>
        {!rowsOnly && project && openWorkflow && (
          <div className="display-foot">
            <PopoverFooter>
              <PopoverFooterRow onClick={() => openWorkflow(project)}>
                Edit workflow…
              </PopoverFooterRow>
            </PopoverFooter>
          </div>
        )}
      </PopoverContent>
    </Popover>
  );
}
