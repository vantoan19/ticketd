import { useState } from "react";
import { lazyView } from "@/app/lazy-view";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { PaneHeaderButton } from "@/components/ui/list-header";
import { Popover, PopoverTrigger } from "@/components/ui/popover";
import { useVisited } from "@/hooks/use-visited";
import type { ProjectField } from "@/lib/api/client";
import { usePreferences } from "@/lib/preferences";
import type {
  DisplayGroupingChoice,
  DisplaySortChoice,
} from "./DisplayMenuContent";
import { LazyTicketBoard } from "./LazyTicketBoard";

const LazyDisplayMenuContent = lazyView(() =>
  import("./DisplayMenuContent").then((module) => module.DisplayMenuContent),
);

/**
 * How the ticket list looks: Layout (List or Board) and Rows (One line or
 * Detailed). Both choices are remembered on this computer like every preference.
 */
export function DisplayMenu({
  onError,
  rowsOnly = false,
  project,
  sorting,
  fields,
  grouping,
  onOpenChange,
}: {
  onError: (message: string) => void;
  /** Plans and Trash take their layout elsewhere; only Rows applies there. */
  rowsOnly?: boolean;
  /** The one Project on show, whose workflow the menu can open. */
  project?: string | undefined;
  /** "Sort by", for a list or Board that can be ordered. */
  sorting?: DisplaySortChoice | undefined;
  /** Its fields, for the Board's cards to choose from. */
  fields?: readonly ProjectField[] | undefined;
  onOpenChange?: ((open: boolean) => void) | undefined;
  grouping?: DisplayGroupingChoice | undefined;
}) {
  const { ticketLayout } = usePreferences();
  const [open, setOpen] = useState(false);
  const opened = useVisited(open);
  // Where the menu also picks the layout, its button names the one in use.
  const layout = ticketLayout === "board" ? "Board" : "List";
  const preloadMenu = () => {
    void LazyDisplayMenuContent.preload({ speculative: true }).catch(() => {});
    if (!rowsOnly)
      void LazyTicketBoard.preload({ speculative: true }).catch(() => {});
  };
  return (
    <Popover
      onOpenChange={(next) => {
        setOpen(next);
        onOpenChange?.(next);
        if (next) preloadMenu();
      }}
    >
      <PopoverTrigger asChild>
        {rowsOnly ? (
          <PaneHeaderButton
            data-display-options=""
            onPointerEnter={preloadMenu}
            onFocus={preloadMenu}
            icon={<DesktopIcon name="SlidersHorizontal" size={15} />}
            label="Display"
          />
        ) : (
          <PaneHeaderButton
            data-view-picker=""
            onPointerEnter={preloadMenu}
            onFocus={preloadMenu}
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
      {opened && (
        <LazyDisplayMenuContent
          onError={onError}
          rowsOnly={rowsOnly}
          project={project}
          sorting={sorting}
          fields={fields}
          grouping={grouping}
        />
      )}
    </Popover>
  );
}
