import type { Meta, StoryObj } from "@storybook/react-vite";
import { FileText } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { GroupHeader } from "./grouped-list";
import { HighlightGroup } from "./highlight-group";
import { Item } from "./item";
import { Pager } from "./pager";
import { RowHighlight } from "./row-highlight";
import { useGroupedListFocus } from "./use-grouped-list";

const documents = [
  "Release notes",
  "Migration guide",
  "Review checklist",
  "Support handoff",
];

function DocumentGroup({
  loading,
  variant,
}: {
  loading: boolean;
  variant: "default" | "navigator" | "ledger" | "ledger-group";
}) {
  const root = useRef<HTMLElement>(null);
  const firstNew = useRef<HTMLButtonElement>(null);
  const highlight = useId();
  const [open, setOpen] = useState(true);
  const [expanded, setExpanded] = useState(false);
  const [selected, setSelected] = useState(documents[0]);
  const rows = expanded ? documents : documents.slice(0, 2);
  const focus = useGroupedListFocus(
    root,
    open ? ["group", ...rows] : ["group"],
    "documents-move",
  );
  useLayoutEffect(() => {
    if (expanded) firstNew.current?.focus();
  }, [expanded]);
  return (
    <section ref={root} aria-label="Documents" className="mx-auto max-w-lg">
      <GroupHeader
        label="Current work"
        count={documents.length}
        roving={focus.item("group")}
        open={open}
        onOpenChange={setOpen}
      />
      {open && (
        <HighlightGroup value={highlight}>
          <ul className="px-3">
            {rows.map((name, index) => (
              <Item key={name} asChild variant={variant}>
                <li>
                  <button
                    {...focus.item(name)}
                    ref={index === 2 ? firstNew : undefined}
                    type="button"
                    aria-current={name === selected ? "page" : undefined}
                    data-selected={name === selected}
                    className="relative isolate flex w-full items-center gap-2 rounded-md px-2 py-1 text-start aria-[current=page]:bg-accent"
                    onClick={() => setSelected(name)}
                  >
                    <RowHighlight attribute="data-selected" />
                    <FileText aria-hidden className="size-4 shrink-0" />
                    {name}
                  </button>
                </li>
              </Item>
            ))}
          </ul>
          <Pager
            more={documents.length - rows.length}
            noun="documents"
            loading={loading}
            onMore={() => setExpanded(true)}
          />
        </HighlightGroup>
      )}
    </section>
  );
}

const meta = {
  title: "Components/Navigation/Grouped list",
  component: DocumentGroup,
  tags: ["autodocs"],
  args: { loading: false, variant: "navigator" },
  argTypes: {
    variant: {
      control: "select",
      options: ["default", "navigator", "ledger", "ledger-group"],
    },
  },
  parameters: {
    layout: "padded",
    docs: {
      description: {
        component: [
          "Use GroupHeader and Item to scan a collection. Keep the total on the heading. Append rows with Pager and move focus to the first new item.",
          "Tab enters the group once. Arrow keys move focus, Enter opens the row or folds the group. Keep selection separate from focus. RowHighlight follows the current document.",
          "Use navigator for split panes and ledger for dense lists. Avoid Previous and Next when people need to keep the rows already loaded.",
          "[Grouped list](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/grouped-list.tsx) · [Pager](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/pager.tsx) · [Documents example](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/documents/Documents.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof DocumentGroup>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Browse: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-grouped-list",
    "intent-pager",
    "intent-load-more",
    "intent-item",
    "intent-row-highlight",
    "intent-keyboard-navigation",
  ],
};
export const Loading: Story = { args: { loading: true } };
