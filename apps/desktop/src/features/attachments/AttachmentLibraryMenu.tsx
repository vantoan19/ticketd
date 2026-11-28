import { useId } from "react";
import { Archive, Ellipsis, Settings } from "lucide-react";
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
  ["added", "Recently added"],
  ["opened", "Recently opened"],
  ["name", "Name"],
  ["largest", "Largest first"],
] as const satisfies ReadonlyArray<readonly [AttachmentBrowseSort, string]>;

const fileTypes = Object.keys(FILE_TYPE_LABELS) as AttachmentBrowseType[];

export function AttachmentLibraryMenu({
  sort,
  fileType,
  counts,
  unusedCount,
  onSort,
  onType,
  onCleanup,
  onQuarantine,
  onSettings,
}: {
  sort: AttachmentBrowseSort;
  fileType: AttachmentBrowseType;
  counts: AttachmentBrowseCounts | null;
  unusedCount: number | undefined;
  onSort: (sort: AttachmentBrowseSort) => void;
  onType: (fileType: AttachmentBrowseType) => void;
  onCleanup: (() => void) | undefined;
  onQuarantine: () => void;
  onSettings: (() => void) | undefined;
}) {
  const sortLabel = useId();
  const typeLabel = useId();
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton label="More library actions" size="icon-compact">
          <Ellipsis />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        align="end"
        alignOffset={-16}
        sideOffset={6}
        className="w-[236px]"
      >
        <DropdownMenuRadioGroup
          aria-labelledby={sortLabel}
          value={sort}
          onValueChange={(value) => {
            const match = SORTS.find(([order]) => order === value);
            if (match) onSort(match[0]);
          }}
        >
          <DropdownMenuLabel id={sortLabel} className="pt-1.5">
            Sort by
          </DropdownMenuLabel>
          {SORTS.map(([key, label]) => (
            <DropdownMenuRadioItem
              key={key}
              value={key}
              className="data-[state=checked]:bg-accent"
            >
              {label}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator className="mx-0 bg-(--group-hairline)" />
        <DropdownMenuRadioGroup
          aria-labelledby={typeLabel}
          value={fileType}
          onValueChange={(value) => {
            const match = fileTypes.find((type) => type === value);
            if (match) onType(match);
          }}
        >
          <DropdownMenuLabel id={typeLabel} className="pt-1.5">
            Type
          </DropdownMenuLabel>
          {fileTypes.map((key) => (
            <DropdownMenuRadioItem
              key={key}
              value={key}
              className={fileType === key ? undefined : "pr-2"}
            >
              {FILE_TYPE_LABELS[key]}
              {counts && (
                <Count className={fileType === key ? "sr-only" : "ml-auto"}>
                  {counts[key]}
                </Count>
              )}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator className="mx-0 bg-(--group-hairline)" />
        {onCleanup && (
          <DropdownMenuItem onSelect={onCleanup}>
            Clean up unused files…
            {unusedCount !== undefined && (
              <Count className="ml-auto">{unusedCount}</Count>
            )}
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
