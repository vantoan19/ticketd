import { useContext } from "react";
import { Columns3, List } from "@/lib/icons";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  PopoverContent,
  PopoverFooter,
  PopoverFooterRow,
  PopoverTitle,
} from "@/components/ui/popover";
import { WorkflowNavigation } from "@/features/workflow/navigation";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { IconButton } from "@/components/ui/icon-button";
import { Picker } from "@/components/ui/picker";
import type { ProjectField } from "@/lib/api/client";
import { setPreference, usePreferences } from "@/lib/preferences";
import type { ListSort } from "./field-views";
import { LazyOnCards } from "./LazyPickers";
import "./display-menu.css";

export type DisplayGroupingChoice = {
  value: "status" | "type";
  onChange: (value: "status" | "type") => void;
};

export type DisplaySortChoice = {
  sort: ListSort | null;
  /** Why the chosen field is left out, or null. */
  missing: string | null;
  fields: ProjectField[];
  onSort: (sort: ListSort) => void;
};

const TIMES = [
  { value: "updated", label: "Last updated" },
  { value: "created", label: "Created" },
];

export function DisplayMenuContent({
  onError,
  rowsOnly,
  project,
  sorting,
  fields,
  grouping,
}: {
  onError: (message: string) => void;
  rowsOnly: boolean;
  project?: string | undefined;
  sorting?: DisplaySortChoice | undefined;
  fields?: readonly ProjectField[] | undefined;
  grouping?: DisplayGroupingChoice | undefined;
}) {
  const { ticketLayout, ticketRows } = usePreferences();
  const openWorkflow = useContext(WorkflowNavigation);

  return (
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
            <LazyOnCards project={project} fields={fields} onError={onError} />
          )}
        {grouping && (
          <>
            <span id="display-groups">Group by</span>
            <SegmentedControl
              compact
              aria-labelledby="display-groups"
              value={grouping.value}
              onValueChange={grouping.onChange}
              options={[
                { value: "status", label: "Status" },
                { value: "type", label: "Type" },
              ]}
            />
          </>
        )}
        {!rowsOnly && sorting && <SortBy {...sorting} />}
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
      {!rowsOnly && openWorkflow && (
        <div className="display-foot">
          <PopoverFooter>
            {project ? (
              <PopoverFooterRow onClick={() => openWorkflow(project)}>
                Edit workflow…
              </PopoverFooterRow>
            ) : (
              <>
                <PopoverFooterRow
                  onClick={() => openWorkflow({ tab: "statuses" })}
                >
                  Workspace workflow…
                </PopoverFooterRow>
                <PopoverFooterRow
                  onClick={() => openWorkflow({ tab: "fields" })}
                >
                  Workspace fields…
                </PopoverFooterRow>
              </>
            )}
          </PopoverFooter>
        </div>
      )}
    </PopoverContent>
  );
}

function SortBy({ sort, missing, fields, onSort }: DisplaySortChoice) {
  // Unset is every list's own order, newest created first.
  const by = sort?.by ?? "created";
  const descending = sort?.descending ?? true;
  const time = TIMES.some(({ value }) => value === by);
  const options = [
    ...TIMES,
    ...fields
      .filter(({ type }) => type !== "link")
      .map(({ id, name }) => ({ value: id, label: name, group: "Fields" })),
    ...(missing
      ? [{ value: by, label: `${sort?.name} (${missing})`, group: "Fields" }]
      : []),
  ];
  const direction = time
    ? descending
      ? "Newest first"
      : "Earliest first"
    : descending
      ? "Descending"
      : "Ascending";
  return (
    <>
      <span aria-hidden="true">Sort by</span>
      <div className="display-sort">
        <Picker
          label="Sort by"
          icon={<></>}
          value={by}
          options={options}
          onValueChange={(value) => {
            const chosen = options.find((option) => option.value === value);
            onSort({
              by: value,
              name: chosen?.label ?? value,
              descending: TIMES.some((option) => option.value === value),
            });
          }}
        />
        <IconButton
          variant="ghost"
          size="icon-compact"
          label={direction}
          onClick={() =>
            onSort({
              by,
              name: sort?.name ?? "Created",
              descending: !descending,
            })
          }
        >
          <DesktopIcon name={descending ? "ArrowDown" : "ArrowUp"} size={14} />
        </IconButton>
      </div>
    </>
  );
}
