import type { Meta, StoryObj } from "@storybook/react-vite";
import { useRef, useState } from "react";
import { Search } from "lucide-react";
import { Button } from "./button";
import { NavigatorSearch } from "./navigator";
import { PaneHeader, PaneHeaderButton } from "./list-header";
import {
  ResizableHandle,
  ResizablePanel,
  ResizablePanelGroup,
} from "./resizable";

const documents = [
  {
    title: "Release notes",
    body: "The new release keeps your place when you reopen a document.",
  },
  {
    title: "Review checklist",
    body: "Verify keyboard navigation and read through the upgrade steps.",
  },
  {
    title: "Migration guide",
    body: "Back up your settings before changing the default location.",
  },
] as const;

function DocumentPanes({
  orientation,
  withHandle,
}: {
  orientation: "horizontal" | "vertical";
  withHandle: boolean;
}) {
  const [document, setDocument] = useState<(typeof documents)[number]>(
    documents[0],
  );
  const [query, setQuery] = useState("");
  const [search, setSearch] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const matches = documents.filter((item) =>
    item.title.toLowerCase().includes(query.trim().toLowerCase()),
  );
  function closeSearch() {
    setQuery("");
    setSearch(false);
    trigger.current?.focus();
  }
  return (
    <div className="h-80">
      <ResizablePanelGroup
        orientation={orientation}
        resizeTargetMinimumSize={{ fine: 8, coarse: 44 }}
      >
        <ResizablePanel
          className="flex h-full min-h-0 flex-col"
          defaultSize="40%"
          minSize="32%"
          maxSize="65%"
        >
          <PaneHeader
            title="Documents"
            titleEditor={
              search ? (
                <NavigatorSearch
                  aria-label="Search documents"
                  placeholder="Search documents…"
                  value={query}
                  onValueChange={setQuery}
                  count={matches.length}
                  onKeyDown={(event) => {
                    if (event.key === "Escape") closeSearch();
                  }}
                />
              ) : undefined
            }
            actions={
              <PaneHeaderButton
                label="Search documents"
                icon={<Search aria-hidden />}
                ref={trigger}
                aria-pressed={search}
                onClick={() => (search ? closeSearch() : setSearch(true))}
              />
            }
          />
          <nav
            aria-label="Documents"
            className="q-scroll flex min-h-0 flex-col overflow-auto p-2"
          >
            {matches.map((item) => (
              <Button
                key={item.title}
                size="sm"
                variant={document === item ? "secondary" : "ghost"}
                aria-current={document === item ? "page" : undefined}
                className="justify-start"
                onClick={() => setDocument(item)}
              >
                <span className="truncate">{item.title}</span>
              </Button>
            ))}
            {!matches.length && <p role="status">No matching documents</p>}
          </nav>
        </ResizablePanel>
        <ResizableHandle
          aria-label="Resize document list"
          withHandle={withHandle}
        />
        <ResizablePanel minSize="35%">
          <PaneHeader title={document.title} titleLevel={2} />
          <p className="p-4">{document.body}</p>
        </ResizablePanel>
      </ResizablePanelGroup>
    </div>
  );
}

const meta = {
  title: "Components/Navigation/Split panes",
  component: DocumentPanes,
  tags: ["autodocs"],
  args: { orientation: "horizontal", withHandle: false },
  argTypes: {
    orientation: {
      control: "inline-radio",
      options: ["horizontal", "vertical"],
    },
  },
  parameters: {
    layout: "padded",
    docs: {
      description: {
        component: [
          "Use a ResizablePanelGroup when the list and reader must stay visible together. Give each panel a single aligned PaneHeader. NavigatorSearch occupies the title slot so the header stays level.",
          "Drag the divider or focus it and press the arrow keys. Space opens search. Escape clears the query, then closes search and returns focus. Filtering preserves the current document.",
          "Avoid squeezing a full reader into a narrow screen. Use a single pane with a way back there. Try vertical orientation for a supporting pane below the content.",
          "[Resizable source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/resizable.tsx) · [PaneHeader](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/list-header.tsx) · [Ticket split](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/TicketWorkspaceView.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof DocumentPanes>;
export default meta;
type Story = StoryObj<typeof meta>;
export const SearchDocuments: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-resizable",
    "intent-resize-split-view",
    "intent-pane-header",
    "intent-navigator-search",
  ],
};
export const Stacked: Story = {
  args: { orientation: "vertical", withHandle: true },
};
