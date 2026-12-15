import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { Item } from "@/components/ui/item";
import { Picker } from "@/components/ui/picker";
import { Reference } from "@/components/ui/reference";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { CatalogTheme } from "./theme";

const examples = {
  review: [
    {
      label: "Current",
      layout: "compact",
      note: "A single line keeps more tickets in view. Narrow panes cut off the end of long titles.",
    },
    {
      label: "Proposed",
      layout: "wrap",
      note: "Wrapping keeps the whole title visible. Compare how many rows fit before scrolling.",
    },
  ],
  alternatives: [
    {
      label: "One line",
      layout: "compact",
      note: "Use for quick scanning when a reference and title identify the ticket.",
    },
    {
      label: "Two lines",
      layout: "context",
      note: "Give status and reference their own line when reviewing a mixed queue.",
    },
  ],
  guidance: [
    {
      label: "Recommended",
      layout: "context",
      note: "The reference and status distinguish tickets even when similar titles are clipped.",
    },
    {
      label: "Counterexample",
      layout: "missing",
      note: "Avoid hiding the reference and status. Similar titles can become indistinguishable at narrow widths.",
    },
  ],
} as const;
type Example = (typeof examples)[keyof typeof examples][number];

export type ComparisonSettings = {
  pairing: keyof typeof examples;
  width: number;
  opposite: boolean;
  content: "normal" | "long" | "many";
  state: "ready" | "empty" | "loading" | "failure";
  selected: string;
};
type Props = ComparisonSettings & {
  change: (settings: Partial<ComparisonSettings>) => void;
  reset: () => void;
};

const titles = [
  "Restore focus",
  "Check keyboard access",
  "Review release notes",
  "Verify scrolling",
  "Publish the guide",
  "Confirm the release date",
];
const dataOptions = [
  { value: "normal", label: "Short titles" },
  { value: "long", label: "Long titles" },
  { value: "many", label: "Many tickets" },
] as const;
const stateOptions = [
  { value: "ready", label: "Ready" },
  { value: "loading", label: "Loading" },
  { value: "empty", label: "Empty" },
  { value: "failure", label: "Failure" },
] as const;

function TicketChoices({
  layout,
  settings,
}: {
  layout: Example["layout"];
  settings: Props;
}) {
  const { state, content, selected, change } = settings;
  if (state === "loading")
    return (
      <div role="status" aria-label="Loading tickets" className="space-y-3 p-3">
        <Skeleton className="h-6 w-3/4" />
        <Skeleton className="h-6 w-2/3" />
      </div>
    );
  if (state === "empty")
    return (
      <p className="p-4 text-sm text-muted-foreground">No matching tickets</p>
    );
  if (state === "failure")
    return (
      <div className="flex flex-wrap items-center justify-between gap-2 p-3">
        <p>Couldn’t load tickets.</p>
        <Button
          variant="outline"
          size="sm"
          onClick={() => change({ state: "ready" })}
        >
          Retry
        </Button>
      </div>
    );
  const count = content === "many" ? 36 : 5;
  return (
    <ul className="p-2">
      {Array.from({ length: count }, (_, index) => {
        const reference = "T-DS" + (index + 1);
        const status = ["Todo", "In progress", "In review", "Done"][index % 4]!;
        const title = titles[index % titles.length]!;
        const label =
          content === "long"
            ? "Restore the selected ticket after a window resize and " +
              title.toLowerCase()
            : title;
        const current = selected === reference;
        return (
          <li key={reference}>
            <Item asChild>
              <button
                type="button"
                aria-pressed={current}
                onClick={() => change({ selected: current ? "" : reference })}
                className="w-full text-start text-sm aria-pressed:bg-accent"
              >
                {layout !== "missing" && (
                  <StatusIcon
                    status={status}
                    decorative={layout === "context"}
                  />
                )}
                {layout !== "context" && layout !== "missing" && (
                  <Reference>{reference}</Reference>
                )}

                <span className="min-w-0 flex-1">
                  <span
                    className={
                      layout === "wrap" ? "block break-words" : "block truncate"
                    }
                  >
                    {label}
                  </span>
                  {layout === "context" && (
                    <span className="flex items-center gap-2 text-xs text-muted-foreground">
                      <Reference>{reference}</Reference>
                      {status}
                    </span>
                  )}
                </span>
              </button>
            </Item>
          </li>
        );
      })}
    </ul>
  );
}

export function Comparison(settings: Props) {
  const base = useContext(CatalogTheme);
  const { width, opposite, content, state, pairing, change, reset } = settings;
  const pixels = Math.max(280, Math.min(1440, Math.round(width)));
  return (
    <div className="space-y-4 p-4">
      <div className="flex flex-wrap items-center gap-3 text-sm">
        <label className="flex items-center gap-2">
          Pane width
          <input
            type="range"
            min={280}
            max={1440}
            step={10}
            aria-label="Pane width"
            className="w-32 accent-foreground"
            value={pixels}
            onChange={(event) =>
              change({ width: event.currentTarget.valueAsNumber })
            }
          />
          <span className="tabular-nums">{pixels}px</span>
        </label>
        <Picker
          label="Content"
          options={[...dataOptions]}
          value={content}
          onValueChange={(value) => change({ content: value, selected: "" })}
        />
        <Picker
          label="State"
          options={[...stateOptions]}
          value={state}
          onValueChange={(value) => change({ state: value })}
        />
        <label className="flex items-center gap-2">
          <Switch
            checked={opposite}
            onCheckedChange={(value) => change({ opposite: value })}
          />
          Opposite themes
        </label>
        <Button size="sm" variant="ghost" onClick={reset}>
          Reset comparison
        </Button>
      </div>
      <div className="flex flex-wrap items-start gap-4">
        {examples[pairing].map(({ label, note, layout }, index) => {
          const theme =
            index === 1 && opposite
              ? base === "light"
                ? "dark"
                : "light"
              : base;
          return (
            <div
              key={label}
              className="min-w-0 max-w-full space-y-2"
              style={{ width: pixels }}
            >
              <div className="flex items-center justify-between gap-2">
                <h2 className="font-semibold">{label}</h2>
                <span className="text-sm capitalize text-muted-foreground">
                  {theme}
                </span>
              </div>
              <div className="q-scroll overflow-x-auto">
                <section
                  aria-label={label}
                  data-theme-preview={theme}
                  style={{ width: pixels }}
                  className="q-scroll max-h-96 overflow-y-auto rounded-lg border border-border"
                >
                  <TicketChoices layout={layout} settings={settings} />
                </section>
              </div>
              <p className="text-sm text-muted-foreground">{note}</p>
            </div>
          );
        })}
      </div>
      <p className="text-sm text-muted-foreground">
        Select a ticket in either pane to follow it in both. Use the toolbar to
        change the theme and copy a link with your settings.
      </p>
    </div>
  );
}
