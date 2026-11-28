import {
  Archive,
  ArrowDownWideNarrow,
  BrushCleaning,
  Ellipsis,
  ListFilter,
  Settings,
} from "lucide-react";
import { Count } from "@/components/ui/count";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import type {
  AttachmentBrowseCounts,
  AttachmentBrowseSort,
  AttachmentBrowseType,
} from "@/lib/api/attachments";

const SORTS = [
  ["added", "Recently added"],
  ["opened", "Recently opened"],
  ["name", "Name"],
  ["largest", "Largest first"],
] as const satisfies ReadonlyArray<readonly [AttachmentBrowseSort, string]>;

export const FILE_TYPE_LABELS = {
  all: "All types",
  pictures: "Pictures",
  pdfs: "PDFs",
  reports: "Reports",
  text: "Text and logs",
  archives: "Archives",
  video: "Video",
} satisfies Record<AttachmentBrowseType, string>;

const fileTypes = Object.keys(FILE_TYPE_LABELS) as AttachmentBrowseType[];

export function AttachmentLibraryMenu({
  sort,
  fileType,
  counts,
  onSort,
  onType,
  onCleanup,
  onQuarantine,
  onSettings,
}: {
  sort: AttachmentBrowseSort;
  fileType: AttachmentBrowseType;
  counts: AttachmentBrowseCounts | null;
  onSort: (sort: AttachmentBrowseSort) => void;
  onType: (fileType: AttachmentBrowseType) => void;
  onCleanup: (() => void) | undefined;
  onQuarantine: () => void;
  onSettings: (() => void) | undefined;
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton label="More library actions">
          <Ellipsis />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" sideOffset={4}>
        <DropdownMenuSub>
          <DropdownMenuSubTrigger>
            <ArrowDownWideNarrow aria-hidden="true" />
            Sort by
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent>
            <DropdownMenuRadioGroup
              value={sort}
              onValueChange={(value) => {
                const match = SORTS.find(([order]) => order === value);
                if (match) onSort(match[0]);
              }}
            >
              {SORTS.map(([key, label]) => (
                <DropdownMenuRadioItem key={key} value={key}>
                  {label}
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
        <DropdownMenuSub>
          <DropdownMenuSubTrigger>
            <ListFilter aria-hidden="true" />
            Type
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent>
            <DropdownMenuRadioGroup
              value={fileType}
              onValueChange={(value) => {
                const match = fileTypes.find((type) => type === value);
                if (match) onType(match);
              }}
            >
              {fileTypes.map((key) => (
                <DropdownMenuRadioItem key={key} value={key}>
                  {FILE_TYPE_LABELS[key]}
                  {counts && <Count className="ml-auto">{counts[key]}</Count>}
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
        <DropdownMenuSeparator />
        {onCleanup && (
          <DropdownMenuItem onSelect={onCleanup}>
            <BrushCleaning aria-hidden="true" />
            Clean up unused files…
          </DropdownMenuItem>
        )}
        <DropdownMenuItem onSelect={onQuarantine}>
          <Archive aria-hidden="true" />
          Quarantine
          {counts && <Count className="ml-auto">{counts.quarantined}</Count>}
        </DropdownMenuItem>
        {onSettings && (
          <DropdownMenuItem onSelect={onSettings}>
            <Settings aria-hidden="true" />
            Files settings
          </DropdownMenuItem>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
