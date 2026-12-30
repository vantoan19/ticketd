import { useEffect, useRef, useState, type Ref } from "react";
import { Button } from "@/components/ui/button";
import { ContextMenuItem } from "@/components/ui/context-menu";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
} from "@/components/ui/popover";
import {
  todayClient,
  type TodayBucket,
  type TodayChoice,
  type TodayTarget,
} from "@/lib/api/today";
import { pagedRead, usePagedRead } from "@/lib/workspace-reads";
import type { GiveChoice } from "./use-today-recipients";
import { TodayGiveMenu } from "./TodayGivePicker";
import { TodayScheduleChoices } from "./TodayScheduleChoices";
import { TodayTicketCopy } from "./TodayTicketCopy";
import { TodayTicketDetails } from "./TodayTicketDetails";

const choiceRead = pagedRead({
  key: "today-choices",
  call: (
    { query, ticketsOnly }: { query: string | null; ticketsOnly: boolean },
    offset,
  ) =>
    offset === 0
      ? todayClient.choices(query, ticketsOnly, 0, 5)
      : todayClient.choices(query, ticketsOnly, offset - 1, 11),
  next: (page, pages) => (page.has_more ? 5 + (pages.length - 1) * 10 : null),
  join: (pages) => {
    // Eligibility can change with time, even without a Workspace write. Overlap
    // by one row to detect when the next page no longer follows the previous one.
    const items: TodayChoice[] = [];
    const seen = new Set<string>();
    for (const page of pages) {
      const last = items.at(-1)?.target;
      const first = page.items[0]?.target;
      if (last && (first?.id !== last.id || first.kind !== last.kind))
        return { items, shifted: true };
      // Two tickets can trade places across an unchanged boundary.
      for (const choice of last ? page.items.slice(1) : page.items) {
        const key = `${choice.target.kind}:${choice.target.id}`;
        if (seen.has(key)) return { items, shifted: true };
        seen.add(key);
        items.push(choice);
      }
    }
    return { items, shifted: false };
  },
  failure: "find records for Today",
  more: "find more records for Today",
});

type Props = {
  inputRef: Ref<HTMLTextAreaElement>;
  day: string;
  initialOpen: boolean;
  busy: boolean;
  disabled: boolean;
  onAdd: (
    targets: TodayTarget[],
    remaining?: number,
    give?: GiveChoice,
    bucket?: TodayBucket,
  ) => Promise<boolean>;
  onOpenTicket?: ((reference: string) => void) | undefined;
  giveChoices?: GiveChoice[] | undefined;
};

export function TodayComposer({
  inputRef,
  day,
  initialOpen,
  busy,
  disabled,
  onAdd,
  onOpenTicket,
  giveChoices,
}: Props) {
  const [choosing, setChoosing] = useState(initialOpen);
  const [wasEmpty, setWasEmpty] = useState(initialOpen);
  if (initialOpen !== wasEmpty) {
    setWasEmpty(initialOpen);
    if (initialOpen) setChoosing(true);
  }
  const [draft, setDraft] = useState("");
  const [expanded, setExpanded] = useState<string>();
  const [scheduling, setScheduling] = useState<string>();
  const query = draft.trim();
  const mention = mentionOnToday(draft, giveChoices);
  const searchable =
    query !== "" && !draft.includes("\n") && !mention?.matches.length;
  const results = usePagedRead(
    choiceRead,
    {
      query: searchable ? query : null,
      ticketsOnly: choosing,
    },
    {
      active: !disabled && (searchable || choosing),
    },
  );
  const shifted = results.value?.shifted;
  const refresh = results.refresh;
  useEffect(() => {
    if (shifted) refresh();
  }, [refresh, shifted]);
  const container = useRef<HTMLDivElement>(null);

  function changeDraft(value: string) {
    setDraft(value);
    setExpanded(undefined);
    setScheduling(undefined);
  }

  async function submit(input = draft, choice?: GiveChoice) {
    if (disabled || busy || !input.trim()) return;
    const recipient = mentionOnToday(input, giveChoices);
    const give = recipient?.words ? (choice ?? recipient.exact) : undefined;
    const words = give ? (recipient?.words ?? input) : input;
    const lines = words.split(/\r?\n/).flatMap((line) => {
      const bare = line.trim().replace(/^(?:[-*+•]|\d+[.)])\s+/, "");
      const words = bare.replace(/^\[ \]\s*/, "");
      return !words || /^\[x\]\s*/i.test(bare) ? [] : [{ line, words }];
    });
    const targets = lines.slice(0, 50).map(({ words }): TodayTarget => ({
      type: "text",
      words,
    }));
    if (!targets.length) return;
    const remaining = lines.slice(50);
    if (await onAdd(targets, remaining.length, give)) {
      setDraft((current) =>
        current === input
          ? remaining.map(({ line }) => line).join("\n")
          : current,
      );
    }
  }

  async function addChoice(
    choice: TodayChoice,
    give?: GiveChoice,
    bucket?: TodayBucket,
  ) {
    if (disabled || busy) return;
    if (await onAdd([choice.target], 0, give, bucket)) {
      if (!choosing) setDraft("");
      container.current
        ?.querySelector("textarea")
        ?.focus({ preventScroll: true });
    }
  }

  return (
    <div ref={container}>
      <form
        className="today-row-main"
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <Button
          type="submit"
          variant="ghost"
          size="icon-sm"
          className="justify-self-center"
          aria-label="Add to-dos"
          disabled={busy || !query || disabled}
        >
          <DesktopIcon name="Plus" size={14} />
        </Button>
        <textarea
          ref={inputRef}
          className="today-inline min-w-0 resize-none rounded-sm bg-transparent py-2 text-sm"
          aria-label="Add a to-do"
          placeholder={
            choosing ? "Write a to-do, or find a ticket" : "Add a to-do"
          }
          rows={draft.includes("\n") ? 4 : 1}
          value={draft}
          disabled={disabled}
          onChange={(event) => changeDraft(event.target.value)}
          onPaste={(event) => {
            const text = event.clipboardData.getData("text");
            if (!/[\r\n]/.test(text)) return;
            event.preventDefault();
            const { selectionStart, selectionEnd } = event.currentTarget;
            const next =
              draft.slice(0, selectionStart) + text + draft.slice(selectionEnd);
            changeDraft(next);
            void submit(next);
          }}
          onKeyDown={(event) => {
            if (
              event.key === "Enter" &&
              !event.shiftKey &&
              !event.nativeEvent.isComposing
            ) {
              event.preventDefault();
              void submit();
            }
            if (event.key === "ArrowDown" && !draft.includes("\n")) {
              const first = container.current?.querySelector<HTMLButtonElement>(
                "[data-today-choice]",
              );
              if (first) {
                event.preventDefault();
                first.focus();
              }
            }
            if (event.key === "Escape" && (choosing || draft)) {
              event.preventDefault();
              if (draft) changeDraft("");
              else setChoosing(false);
            }
          }}
        />
        {!choosing && !query && !disabled && (
          <Button
            type="button"
            variant="outline"
            size="compact"
            aria-expanded={false}
            onClick={() => setChoosing(true)}
          >
            Choose tickets
          </Button>
        )}
        {query && (
          <Button type="submit" size="sm" disabled={busy || disabled}>
            Add
          </Button>
        )}
      </form>
      {!disabled && !!mention?.words && mention.matches.length > 0 && (
        <ul
          aria-label="Matching agents"
          className="rounded-md border border-border bg-popover p-1 shadow-md"
        >
          {mention.matches.map((choice) => (
            <li key={`${choice.to.kind}:${choice.to.id}`}>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                data-today-choice
                className="w-full justify-between"
                disabled={busy}
                onClick={() => {
                  void submit(draft, choice);
                  container.current?.querySelector("textarea")?.focus();
                }}
              >
                {choice.name}
                {choice.description && (
                  <span className="truncate text-muted-foreground">
                    {choice.description}
                  </span>
                )}
              </Button>
            </li>
          ))}
        </ul>
      )}
      {draft.split(/\r?\n/).length > 50 && (
        <p className="text-sm text-muted-foreground">
          Up to 50 to-dos at a time. The remaining lines stay here.
        </p>
      )}
      {!disabled && (choosing || searchable) && (
        <div className="mt-5">
          {choosing && (
            <div className="mb-1 flex items-center justify-between">
              <h3 className="text-(length:--text-reading) leading-(--text-reading-line) font-medium">
                {searchable ? "Tickets" : "Choose tickets"}
              </h3>
              <Button
                variant="ghost"
                size="compact"
                className="-me-2.5"
                onClick={() => setChoosing(false)}
              >
                Close
              </Button>
            </div>
          )}
          {results.value && (
            <>
              <ul
                className={
                  searchable && !choosing
                    ? "rounded-md border border-border bg-popover px-3 shadow-md"
                    : undefined
                }
                aria-label={
                  searchable ? "Matching records" : "Available tickets"
                }
              >
                {results.value.items.map((choice) => {
                  const reference =
                    choosing && !searchable ? choice.reference : null;
                  return (
                    <ContextMenuTarget
                      key={choice.target.id}
                      label={choice.title + " actions"}
                      disabled={!reference}
                      indicators
                      menu={() =>
                        reference && (
                          <>
                            {onOpenTicket && (
                              <ContextMenuItem
                                onSelect={() => onOpenTicket(reference)}
                              >
                                Open ticket
                              </ContextMenuItem>
                            )}
                            <ContextMenuItem
                              disabled={busy}
                              onSelect={() => void addChoice(choice)}
                            >
                              Add to your to-dos
                            </ContextMenuItem>
                            {giveChoices?.length !== 0 && (
                              <TodayGiveMenu
                                reference={reference}
                                title={choice.title}
                                choices={giveChoices}
                                disabled={busy || !giveChoices}
                                onChoose={(give) =>
                                  void addChoice(choice, give)
                                }
                              />
                            )}
                            <ContextMenuItem
                              disabled={busy}
                              onSelect={() => setScheduling(choice.target.id)}
                            >
                              Another day
                            </ContextMenuItem>
                            <TodayTicketCopy
                              reference={reference}
                              title={choice.title}
                            />
                          </>
                        )
                      }
                    >
                      <li className="today-row-divider">
                        <Popover
                          open={scheduling === choice.target.id}
                          onOpenChange={(open) => {
                            if (!open) setScheduling(undefined);
                          }}
                        >
                          <PopoverAnchor asChild>
                            <div className="flex min-h-11 flex-wrap items-center gap-x-3 gap-y-1 py-1">
                              <button
                                type="button"
                                data-today-choice
                                className="flex min-w-0 flex-1 items-center gap-3 rounded-sm text-left text-sm focus-visible:ring-2 focus-visible:ring-ring"
                                aria-expanded={
                                  choice.reference
                                    ? expanded === choice.target.id
                                    : undefined
                                }
                                onClick={() =>
                                  choice.reference
                                    ? setExpanded(
                                        expanded === choice.target.id
                                          ? undefined
                                          : choice.target.id,
                                      )
                                    : void addChoice(choice)
                                }
                              >
                                <span
                                  className="mx-0.75 size-4.5 shrink-0 rounded-sm border border-dashed border-muted-foreground"
                                  aria-hidden="true"
                                />
                                <span className="min-w-0 break-words">
                                  {choice.title}
                                </span>
                              </button>
                              {choice.reason && (
                                <span className="text-ui leading-(--text-ui-line) text-muted-foreground">
                                  {choice.reason}
                                </span>
                              )}
                              <Button
                                variant="outline"
                                size="compact"
                                className="min-w-13"
                                aria-label={`Add ${choice.title}`}
                                disabled={busy}
                                onClick={() => void addChoice(choice)}
                              >
                                Add
                              </Button>
                            </div>
                          </PopoverAnchor>
                          <PopoverContent className="w-auto" align="start">
                            <TodayScheduleChoices
                              day={day}
                              onSchedule={(bucket) => {
                                setScheduling(undefined);
                                void addChoice(choice, undefined, bucket);
                              }}
                            />
                          </PopoverContent>
                        </Popover>
                        {choice.reference && expanded === choice.target.id && (
                          <TodayTicketDetails reference={choice.reference} />
                        )}
                      </li>
                    </ContextMenuTarget>
                  );
                })}
              </ul>
              {results.value.items.length === 0 && (
                <p className="py-3 text-sm text-muted-foreground">
                  {searchable
                    ? "No matching records. Press Enter to add your words."
                    : "No tickets are ready. Type to find another ticket."}
                </p>
              )}
              {results.more && (
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={results.loadingMore}
                  onClick={results.showMore}
                >
                  Show more
                </Button>
              )}
            </>
          )}
          {(choosing || searchable) && results.failure && (
            <p className="py-2 text-sm text-muted-foreground">
              {results.failure.title}.{" "}
              <Button
                variant="ghost"
                size="sm"
                onClick={() => void results.retry()}
              >
                Retry
              </Button>
            </p>
          )}
        </div>
      )}
    </div>
  );
}

function mentionOnToday(draft: string, choices: GiveChoice[] | undefined) {
  if (draft.includes("\n")) return null;
  const match = /(?:^|\s)@([^@\r\n]*)$/.exec(draft);
  if (!match) return null;
  const query = match[1]!.trim().toLocaleLowerCase();
  const words = draft.slice(0, match.index).trimEnd();
  const matches =
    choices?.filter(
      ({ name, handle }) =>
        name.toLocaleLowerCase().includes(query) ||
        handle?.toLocaleLowerCase().replace(/^@/, "").includes(query),
    ) ?? [];
  const exact = matches.filter(
    ({ name, handle }) =>
      query === name.toLocaleLowerCase() ||
      query === handle?.toLocaleLowerCase().replace(/^@/, ""),
  );
  return { words, matches, exact: exact.length === 1 ? exact[0] : undefined };
}
