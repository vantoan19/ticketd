import { useId, type ComponentProps, type RefObject } from "react";
import { LibraryTagDisplayOptions } from "@/features/tags/LibraryTagControls";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { Count } from "@/components/ui/count";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import type {
  AttachmentBrowseCounts,
  AttachmentBrowseSort,
  AttachmentBrowseType,
} from "@/lib/api/attachments";
import { FILE_TYPE_LABELS } from "./file-words";

const SORTS = [
  ["added", "Recently added", "CalendarPlus"],
  ["opened", "Recently opened", "Clock"],
  ["name", "Name", "ArrowDownAZ"],
  ["largest", "Largest first", "ArrowDownWideNarrow"],
] as const satisfies ReadonlyArray<
  readonly [AttachmentBrowseSort, string, DesktopIconName]
>;

const TYPE_ICONS: Record<AttachmentBrowseType, DesktopIconName> = {
  all: "Files",
  pictures: "Image",
  pdfs: "FileText",
  reports: "FileCode",
  text: "FileType",
  archives: "FileArchive",
  video: "Film",
};

const fileTypes = Object.keys(FILE_TYPE_LABELS) as AttachmentBrowseType[];

export function AttachmentLibraryMenu({
  grouping,
  displayOnly,
  sort,
  fileType,
  counts,
  unusedCount,
  onSort,
  onType,
  onCleanup,
  onFindDuplicates,
  triggerRef,
  onQuarantine,
  onSettings,
}: {
  grouping: ComponentProps<typeof LibraryTagDisplayOptions>;
  displayOnly: boolean;
  sort: AttachmentBrowseSort;
  fileType: AttachmentBrowseType;
  counts: AttachmentBrowseCounts | null;
  unusedCount: number | undefined;
  onSort: (sort: AttachmentBrowseSort) => void;
  onType: (fileType: AttachmentBrowseType) => void;
  onCleanup: (() => void) | undefined;
  onFindDuplicates: (() => void) | undefined;
  triggerRef?: RefObject<HTMLButtonElement | null>;
  onQuarantine: () => void;
  onSettings: (() => void) | undefined;
}) {
  const sortLabel = useId();
  const typeLabel = useId();
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton
          ref={triggerRef}
          label="More library actions"
          size="icon-compact"
        >
          <DesktopIcon name="Ellipsis" />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        align="end"
        data-library-overlay
        alignOffset={-16}
        sideOffset={6}
        className="w-59 max-h-(--radix-dropdown-menu-content-available-height)!"
      >
        {!displayOnly && onFindDuplicates && (
          <>
            <DropdownMenuItem onSelect={onFindDuplicates}>
              <DesktopIcon name="FolderSearch" />
              Find duplicate files…
            </DropdownMenuItem>
            <DropdownMenuSeparator variant="group" />
          </>
        )}
        <LibraryTagDisplayOptions {...grouping} />
        {!displayOnly && (
          <>
            <DropdownMenuSeparator variant="group" />
            <DropdownMenuRadioGroup
              aria-labelledby={sortLabel}
              value={sort}
              onValueChange={(value) => {
                const match = SORTS.find(([order]) => order === value);
                if (match) onSort(match[0]);
              }}
            >
              <DropdownMenuLabel id={sortLabel} size="compact">
                Sort by
              </DropdownMenuLabel>
              {SORTS.map(([key, label, icon]) => (
                <DropdownMenuRadioItem key={key} value={key} fillSelected>
                  <DesktopIcon name={icon} />
                  {label}
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
            <DropdownMenuSeparator variant="group" />
            <DropdownMenuRadioGroup
              aria-labelledby={typeLabel}
              value={fileType}
              onValueChange={(value) => {
                const match = fileTypes.find((type) => type === value);
                if (match) onType(match);
              }}
            >
              <DropdownMenuLabel id={typeLabel} size="compact">
                Type
              </DropdownMenuLabel>
              {fileTypes.map((key) => {
                const icon = TYPE_ICONS[key];
                return (
                  <DropdownMenuRadioItem
                    key={key}
                    value={key}
                    count={counts?.[key]}
                  >
                    <DesktopIcon name={icon} />
                    {FILE_TYPE_LABELS[key]}
                  </DropdownMenuRadioItem>
                );
              })}
            </DropdownMenuRadioGroup>
            <DropdownMenuSeparator variant="group" />
            {onCleanup && (
              <DropdownMenuItem onSelect={onCleanup}>
                <DesktopIcon name="Eraser" />
                Clean up unused files…
                {unusedCount !== undefined && (
                  <Count className="ml-auto">{unusedCount}</Count>
                )}
              </DropdownMenuItem>
            )}
            <DropdownMenuItem onSelect={onQuarantine}>
              <DesktopIcon name="Archive" />
              Quarantine
              {counts && (
                <Count className="ml-auto">{counts.quarantined}</Count>
              )}
            </DropdownMenuItem>
            {onSettings && (
              <DropdownMenuItem onSelect={onSettings}>
                <DesktopIcon name="Settings" />
                Storage settings
              </DropdownMenuItem>
            )}
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
