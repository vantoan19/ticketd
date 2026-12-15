import type { Meta, StoryObj } from "@storybook/react-vite";
import { shortcut } from "@/lib/shortcuts";
import { CommandBlock } from "./command-block";
import { PathText } from "./path-text";
import { SearchHighlight } from "./search-highlight";
import { Kbd, KeyChords } from "./kbd";

function FileReference({
  path,
  layout,
  query,
  plain,
}: {
  path: string;
  layout: "stacked" | "inline" | "folder";
  query: string;
  plain: boolean;
}) {
  return (
    <div className="grid w-sm max-w-full min-w-0 gap-3 text-sm">
      <PathText path={path} layout={layout} />
      <p className="wrap-anywhere">
        <SearchHighlight
          text={"Matched file • " + path.split(/[\\/]/).pop()}
          terms={[query]}
        />
      </p>
      <p className="flex flex-wrap items-center gap-2">
        Desktop command palette{" "}
        <KeyChords keys={shortcut("command-palette").keys} />
      </p>
      {!plain && (
        <p className="text-xs text-muted-foreground">
          Replace TICKET with its reference.
        </p>
      )}
      <CommandBlock
        command={plain ? "Summarize the weekly review." : "ticketd show TICKET"}
        plain={plain}
        copyLabel={plain ? "Copy prompt" : "Copy ticket command"}
      />
    </div>
  );
}

const meta = {
  title: "Components/Paths and commands",
  component: FileReference,
  subcomponents: { PathText, SearchHighlight, KeyChords, Kbd, CommandBlock },
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Required — preserve the full path in the tooltip. Use literal highlights for search and platform keys from the shortcut registry. Default — keep a filename above its parent. Use inline text in a sentence. Name the copy action and explain uppercase placeholders. Plain text omits the shell prompt. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/path-text.tsx) · [Related example](./?path=/story/components-icon-actions--file-actions)",
      },
    },
  },
  args: {
    path: "/projects/release/quality/reports/2026/first-quarter/retrospectives/weekly-review.md",
    layout: "stacked",
    query: ".md",
    plain: false,
  },
  argTypes: {
    layout: { options: ["stacked", "inline", "folder"], control: "radio" },
  },
} satisfies Meta<typeof FileReference>;
export default meta;
type Story = StoryObj<typeof meta>;
export const LongPath: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-path-text",
    "intent-command-block",
    "intent-search-highlight",
    "intent-keyboard-shortcut",
    "intent-kbd",
    "intent-long-path",
  ],
};
export const PlainText: Story = { args: { plain: true, layout: "inline" } };
