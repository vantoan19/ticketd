/** What the next message from a discussion would carry, each part with a way to skip it. */
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Tooltip } from "@/components/ui/tooltip";
import type { ContextSection } from "@/lib/api/agent-requests";
import {
  alwaysSent,
  useContextSections,
  WITHHELD_MEMORY,
} from "./context-sections";

/** The source a discussion is on, as the list names it. */
export type About = { title: string; text?: string | undefined };

export function MessageContext({
  owner,
  name,
  about,
  load,
  quotedFrom,
  excluded,
  onExclude,
  compact = false,
  open: openFromOutside,
  onOpenChange,
}: {
  owner: string;
  name: string;
  about: About;
  load: () => Promise<ContextSection[]>;
  quotedFrom: string;
  excluded: string[];
  onExclude: (ids: string[]) => void;
  /** Named by its icon alone until something is skipped. */
  compact?: boolean;
  /** Opened from a menu elsewhere, so it needs no button until something is skipped. */
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const [ownOpen, setOwnOpen] = useState(false);
  const open = openFromOutside ?? ownOpen;
  const setOpen = onOpenChange ?? setOwnOpen;
  const { sections, failure } = useContextSections(open, owner, load);
  const unadvised = excluded.some((id) => id.endsWith(":defaults"));
  const shown = sections.filter(
    (section) =>
      section.body &&
      section.id !== WITHHELD_MEMORY &&
      !(unadvised && section.id.endsWith(":advisers")),
  );

  const box = (section: ContextSection, label: string) => (
    <input
      type="checkbox"
      aria-label={label}
      checked={!excluded.includes(section.id)}
      onChange={(event) =>
        onExclude(
          event.target.checked
            ? excluded.filter((id) => id !== section.id)
            : [...excluded, section.id],
        )
      }
    />
  );

  const row = (section: ContextSection) => {
    if (section.id.endsWith(":passage"))
      return (
        <div key={section.id} className="discussion-context-source">
          <label>
            <DesktopIcon name="FileText" />
            <span>{about.title}</span>
            {box(section, `Include ${about.title}`)}
          </label>
          {about.text && <p>“{about.text}”</p>}
        </div>
      );
    const fixed = alwaysSent(section);
    const words = section.id.endsWith(":surrounding")
      ? "Include the surrounding paragraph"
      : section.id.endsWith(":thread")
        ? "Include the earlier replies"
        : section.id.endsWith(":change")
          ? "The requested change"
          : section.id.endsWith(":advisers")
            ? `Who ${name} may ask`
            : section.id.startsWith("advice:")
              ? "Advice already received"
              : section.kind === "agent_defaults"
                ? `Include instructions from ${name}`
                : section.kind === "memory"
                  ? `Include the memory “${section.body}”`
                  : section.body;
    return (
      <Tooltip key={section.id} content={section.body}>
        {fixed ? (
          <p tabIndex={0}>{words}</p>
        ) : (
          <label>
            {box(section, words)}
            <span>{words}</span>
          </label>
        )}
      </Tooltip>
    );
  };

  const group = (title: string, members: ContextSection[]) =>
    members.length > 0 && (
      <section aria-label={title}>{members.map(row)}</section>
    );

  return (
    <Popover open={open} onOpenChange={setOpen}>
      {onOpenChange && !excluded.length && (
        <PopoverAnchor asChild>
          <span />
        </PopoverAnchor>
      )}
      {(!onOpenChange || excluded.length > 0) && (
        <PopoverTrigger asChild>
          {compact && !excluded.length ? (
            <IconButton
              type="button"
              label={`Context for ${name}`}
              size="icon-control"
            >
              <DesktopIcon name="ShieldCheck" />
            </IconButton>
          ) : (
            <Button type="button" variant="ghost" size="control">
              <DesktopIcon
                name={compact ? "ShieldCheck" : "Paperclip"}
                size={compact ? 16 : 14}
              />
              {!excluded.length
                ? "Context"
                : `${compact ? "" : "Context · "}${excluded.length} skipped`}
            </Button>
          )}
        </PopoverTrigger>
      )}
      <PopoverContent
        variant="form-footer"
        align="end"
        sideOffset={6}
        aria-label="Message context"
      >
        <div className="discussion-context">
          <header>
            <h3>Context for {name}</h3>
            <Button
              type="button"
              variant="ghost-foreground"
              size="control"
              onClick={() => setOpen(false)}
            >
              Done
            </Button>
          </header>
          <div className="discussion-context-list q-scroll">
            {failure && <p role="alert">{failure.title}</p>}
            {group(
              quotedFrom,
              shown.filter(
                (section) =>
                  section.kind === "task_context" &&
                  !section.id.endsWith(":change"),
              ),
            )}
            {group(
              "Instructions",
              shown.filter((section) => section.kind === "agent_defaults"),
            )}
            {group(
              "Saved memory",
              shown.filter((section) => section.kind === "memory"),
            )}
            {sections.some((section) => section.id === WITHHELD_MEMORY) && (
              <p>
                Saved memory is left out: this app can’t keep it to one Agent.
              </p>
            )}
            {group(
              "Change request",
              shown.filter((section) => section.id.endsWith(":change")),
            )}
          </div>
          <p className="discussion-context-foot">
            {name} can also look up workspace records you have access to.
          </p>
        </div>
      </PopoverContent>
    </Popover>
  );
}
