/** The pages of a large Design, in the path above the canvas. */
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { DesignPage } from "@/lib/api/bindings/DesignPage";

export function PageMenu({
  pages,
  page,
  onPage,
}: {
  pages: DesignPage[];
  page: string;
  onPage: (id: string) => void;
}) {
  const title = pages.find((each) => each.id === page)?.title ?? "";
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size="sm"
          data-path-list=""
          aria-label={`Page: ${title}`}
        >
          <DesktopIcon name="Layers" size={14} />
          <span className="truncate">{title}</span>
          <DesktopIcon name="ChevronDown" size={12} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" data-screens="">
        {pages.map((each) => (
          <DropdownMenuItem
            key={each.id}
            aria-current={each.id === page || undefined}
            onSelect={() => onPage(each.id)}
          >
            <span className="truncate">{each.title}</span>
            {each.id === page && <DesktopIcon name="Check" size={14} />}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
