import { Ellipsis } from "lucide-react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import type { AttachmentBrowseSort } from "@/lib/api/attachments";

const SORTS = [
  ["added", "Recently added"],
  ["opened", "Recently opened"],
  ["name", "Name"],
  ["largest", "Largest first"],
] as const satisfies ReadonlyArray<readonly [AttachmentBrowseSort, string]>;

export function AttachmentLibraryMenu({
  sort,
  onSort,
  onCleanup,
  onSettings,
}: {
  sort: AttachmentBrowseSort;
  onSort: (sort: AttachmentBrowseSort) => void;
  onCleanup: (() => void) | undefined;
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
          <DropdownMenuSubTrigger>Sort by</DropdownMenuSubTrigger>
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
        {onCleanup && (
          <DropdownMenuItem onSelect={onCleanup}>
            Clean up unused files…
          </DropdownMenuItem>
        )}
        {onSettings && (
          <DropdownMenuItem onSelect={onSettings}>
            Files settings
          </DropdownMenuItem>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
