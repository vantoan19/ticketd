/** Every screen by name: a menu from the header, or a panel you search. */
import { useEffect, useRef, useState, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useScreenPicture, type PictureSource } from "./use-screen-picture";
import { CanvasPanel } from "./floats";

export type ListSection = {
  title: string;
  screens: {
    id: string;
    title: string;
    comments: number;
    /** The number the canvas shows it under, in a large Design. */
    number?: string | undefined;
  }[];
};

/** More screens than this are searched in a panel, not listed in a menu. */
export const SEARCHED = 30;

function Thumbnail({
  source,
  screen,
}: {
  source: PictureSource | null;
  screen: string;
}) {
  const { url } = useScreenPicture(source, screen, 200);
  return (
    <span className="design-list-thumb" aria-hidden="true">
      {url && <img src={url} alt="" />}
    </span>
  );
}

export function ScreenMenu({
  trigger,
  sections,
  here,
  pictures,
  onOpen,
  onAll,
}: {
  trigger: ReactNode;
  sections: ListSection[];
  here: string | null;
  pictures: PictureSource | null;
  onOpen: (id: string) => void;
  onAll: () => void;
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>{trigger}</DropdownMenuTrigger>
      <DropdownMenuContent align="start" data-screens="">
        <DropdownMenuItem onSelect={onAll}>
          <DesktopIcon name="LayoutGrid" size={14} />
          <span>All screens</span>
          {!here && <DesktopIcon name="Check" size={14} />}
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        {sections.map((section, at) => (
          <div key={at} role="group">
            {section.title && (
              <DropdownMenuLabel>{section.title}</DropdownMenuLabel>
            )}
            {section.screens.map((screen) => (
              <DropdownMenuItem
                key={screen.id}
                aria-current={screen.id === here || undefined}
                onSelect={() => onOpen(screen.id)}
              >
                <Thumbnail source={pictures} screen={screen.id} />
                <span className="truncate">{screen.title}</span>
                {screen.comments > 0 && (
                  <small>
                    <DesktopIcon name="MessageSquare" size={13} />
                    {screen.comments}
                  </small>
                )}
                {screen.id === here && <DesktopIcon name="Check" size={14} />}
              </DropdownMenuItem>
            ))}
          </div>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export function ScreenSearch({
  sections,
  onOpen,
  onClose,
}: {
  sections: ListSection[];
  onOpen: (id: string) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  // The search takes the keys, but not from a screen: going back from one
  // leaves them on it, though the panel comes back with All screens.
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!document.activeElement?.closest(".react-flow__node"))
      field.current?.focus();
  }, []);
  const all = sections.flatMap((section) =>
    section.screens.map(({ id, title, number }) => ({
      id,
      name: number ? `${number} · ${title}` : title,
    })),
  );
  const found = all.filter((screen) =>
    screen.name.toLowerCase().includes(query.trim().toLowerCase()),
  );
  return (
    <CanvasPanel title={`${all.length} screens`} onClose={onClose}>
      <input
        ref={field}
        type="search"
        aria-label="Find a screen"
        placeholder="Find a screen…"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter" && found[0]) onOpen(found[0].id);
        }}
      />
      <ul className="design-results">
        {found.map((screen) => (
          <li key={screen.id}>
            <button type="button" onClick={() => onOpen(screen.id)}>
              {screen.name}
            </button>
          </li>
        ))}
        {!found.length && <li role="status">No matching screens</li>}
      </ul>
    </CanvasPanel>
  );
}
