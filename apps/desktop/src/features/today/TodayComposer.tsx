import { useRef, useState, type Ref } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  todayClient,
  type TodayChoice,
  type TodayTarget,
} from "@/lib/api/today";
import { read, useRead } from "@/lib/workspace-reads";
import type { GiveChoice } from "./use-today-recipients";
import { TodayTicketDetails } from "./TodayTicketDetails";

const choiceRead = read({
  key: "today-choices",
  call: async ({
    query,
    ticketsOnly,
    pages,
  }: {
    query: string | null;
    ticketsOnly: boolean;
    pages: number;
  }) => {
    const result = await Promise.all(
      Array.from({ length: pages }, (_, page) =>
        todayClient.choices(
          query,
          ticketsOnly,
          page === 0 ? 0 : 5 + (page - 1) * 10,
          page === 0 ? 5 : 10,
        ),
      ),
    );
    return {
      items: result.flatMap(({ items }) => items),
      hasMore: result.at(-1)?.has_more ?? false,
    };
  },
  failure: "find records for Today",
});

type Props = {
  inputRef: Ref<HTMLTextAreaElement>;
  initialOpen: boolean;
  compact?: boolean;
  busy: boolean;
  disabled: boolean;
  onAdd: (
    targets: TodayTarget[],
    remaining?: number,
    give?: GiveChoice,
  ) => Promise<boolean>;
  giveChoices?: GiveChoice[] | undefined;
};

export function TodayComposer({
  inputRef,
  initialOpen,
  compact = false,
  busy,
  disabled,
  onAdd,
  giveChoices,
}: Props) {
  const [choosing, setChoosing] = useState(initialOpen);
  const [draft, setDraft] = useState("");
  const [limit, setLimit] = useState({ query: "", pages: 1 });
  const [expanded, setExpanded] = useState<string>();
  const query = draft.trim();
  const mention = mentionOnToday(draft, giveChoices);
  const searchable =
    query !== "" && !draft.includes("\n") && !mention?.matches.length;
  const results = useRead(
    choiceRead,
    {
      query: searchable ? query : null,
      ticketsOnly: choosing,
      pages: limit.query === query ? limit.pages : 1,
    },
    {
      active: !disabled && (searchable || choosing),
      keepPreviousData: limit.query === query && limit.pages > 1,
    },
  );
  const container = useRef<HTMLDivElement>(null);

  function changeDraft(value: string) {
    setDraft(value);
    setLimit({ query: value.trim(), pages: 1 });
    setExpanded(undefined);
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

  async function addChoice(choice: TodayChoice) {
    if (await onAdd([choice.target])) {
      if (!choosing) setDraft("");
      container.current
        ?.querySelector("textarea")
        ?.focus({ preventScroll: true });
    }
  }

  return (
    <div ref={container}>
      <form
        className="flex min-h-11 items-center gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <Button
          type="submit"
          variant="ghost"
          size="icon-sm"
          aria-label="Add to-dos"
          disabled={busy || !query || disabled}
        >
          <DesktopIcon name="Plus" size={14} />
        </Button>
        <textarea
          ref={inputRef}
          className="min-w-0 flex-1 resize-none rounded-sm bg-transparent py-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
          aria-label="Add a to-do"
          placeholder={
            choosing
              ? "Write a to-do, or find a ticket"
              : compact
                ? "Add a to-do"
                : "Write a to-do, or find anything"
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
        {compact && !choosing && !query && !disabled && (
          <Button
            variant="ghost"
            size="sm"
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
      {!disabled && (!compact || choosing || searchable) && (
        <div className="mt-4">
          <div className="flex items-center justify-between">
            {choosing ? (
              <h3 className="font-medium">
                {searchable ? "Tickets" : "Choose tickets"}
              </h3>
            ) : (
              !compact && (
                <Button
                  variant="ghost"
                  size="sm"
                  aria-expanded={false}
                  onClick={() => setChoosing(true)}
                >
                  Choose tickets
                </Button>
              )
            )}
            {choosing && (
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setChoosing(false)}
              >
                Close
              </Button>
            )}
          </div>
          {(choosing || searchable) && results.value && (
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
                {results.value.items.map((choice) => (
                  <li key={choice.target.id} className="border-b border-border">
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
                          className="size-4 shrink-0 rounded-sm border border-dashed border-muted-foreground"
                          aria-hidden="true"
                        />
                        <span className="min-w-0 break-words">
                          {choice.title}
                        </span>
                      </button>
                      {choice.reason && (
                        <span className="text-xs text-muted-foreground">
                          {choice.reason}
                        </span>
                      )}
                      <Button
                        variant="outline"
                        size="sm"
                        aria-label={`Add ${choice.title}`}
                        disabled={busy}
                        onClick={() => void addChoice(choice)}
                      >
                        Add
                      </Button>
                    </div>
                    {choice.reference && expanded === choice.target.id && (
                      <TodayTicketDetails reference={choice.reference} />
                    )}
                  </li>
                ))}
              </ul>
              {results.value.items.length === 0 && (
                <p className="py-3 text-sm text-muted-foreground">
                  {searchable
                    ? "No matching records. Press Enter to add your words."
                    : "No tickets are ready. Type to find another ticket."}
                </p>
              )}
              {results.value.hasMore && (
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() =>
                    setLimit({
                      query,
                      pages: (limit.query === query ? limit.pages : 1) + 1,
                    })
                  }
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
