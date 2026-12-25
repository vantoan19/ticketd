import { useRef, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Tooltip } from "@/components/ui/tooltip";

function pageParts(path: string) {
  const split = path.lastIndexOf("/") + 1;
  return { file: path.slice(split), folder: path.slice(0, split) || "/" };
}

function PageName({
  path,
  compact = false,
}: {
  path: string;
  compact?: boolean;
}) {
  const { file, folder } = pageParts(path);
  const folders = folder.split("/").filter(Boolean);
  const shortFolder = folders.length > 1 ? `…/${folders.at(-1)}/` : folder;
  return (
    <span className="html-page-name">
      <span className="html-page-filename">{file}</span>
      <span className="html-page-folder">{compact ? shortFolder : folder}</span>
    </span>
  );
}

export function HtmlPagePicker({
  pages,
  start,
  current,
  onSelect,
}: {
  pages: string[];
  start: string;
  current: string;
  onSelect: (path: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const search = useRef<HTMLInputElement>(null);
  const label = `Page: ${current}`;
  const pageLabel = (
    <>
      <span>Page</span>
      <PageName path={current} compact />
    </>
  );

  if (!pages.length || (pages.length === 1 && /^index\.html?$/i.test(start)))
    return null;

  if (pages.length === 1)
    return (
      <Select value={current} onValueChange={onSelect}>
        <Tooltip content={current}>
          <SelectTrigger aria-label={label} data-html-page-trigger="" size="sm">
            <SelectValue>{pageLabel}</SelectValue>
          </SelectTrigger>
        </Tooltip>
        <SelectContent side="top" align="center">
          <SelectGroup>
            <SelectItem value={current} aria-label={current}>
              <PageName path={current} />
            </SelectItem>
          </SelectGroup>
        </SelectContent>
      </Select>
    );

  const term = query.trim().toLocaleLowerCase();
  const matches = term
    ? pages.filter((path) => path.toLocaleLowerCase().includes(term))
    : pages;
  function choose(path: string) {
    onSelect(path);
    setOpen(false);
    setQuery("");
  }
  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) setQuery("");
      }}
    >
      <Tooltip content={current}>
        <PopoverTrigger asChild>
          <Button
            aria-label={label}
            data-html-page-trigger=""
            variant="secondary"
            size="compact"
          >
            {pageLabel}
            <DesktopIcon name="ChevronDown" data-icon="inline-end" />
          </Button>
        </PopoverTrigger>
      </Tooltip>
      <PopoverContent
        aria-label="Pages in the HTML bundle"
        data-html-page-picker=""
        data-pin-search=""
        side="top"
        align="start"
        variant="constrained-list"
        collisionPadding={12}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          search.current?.focus();
        }}
      >
        <Command label="Search pages" shouldFilter={false}>
          <CommandInput
            ref={search}
            aria-label="Search pages"
            placeholder="Search pages"
            value={query}
            onValueChange={setQuery}
            trailing={
              <span
                className="html-page-count"
                role="status"
                aria-live="polite"
              >
                {term
                  ? `${matches.length} of ${pages.length} pages`
                  : `${pages.length} pages`}
              </span>
            }
          />
          <CommandList>
            <CommandEmpty>
              No matching pages
              <Button
                variant="link"
                size="xs"
                onClick={() => {
                  setQuery("");
                  search.current?.focus();
                }}
              >
                Clear search
              </Button>
            </CommandEmpty>
            <CommandGroup>
              {matches.map((path) => (
                <CommandItem
                  key={path}
                  value={path}
                  aria-label={path}
                  aria-current={path === current ? "page" : undefined}
                  onSelect={() => choose(path)}
                >
                  <PageName path={path} />
                  {path === start && (
                    <span className="html-page-start">Start page</span>
                  )}
                  {path === current && <DesktopIcon name="Check" />}
                </CommandItem>
              ))}
            </CommandGroup>
          </CommandList>
        </Command>
        <div className="html-page-picker-footer">
          <Button variant="ghost" size="compact" onClick={() => choose(start)}>
            <DesktopIcon name="Undo2" data-icon="inline-start" />
            Go to start page
          </Button>
        </div>
      </PopoverContent>
    </Popover>
  );
}
