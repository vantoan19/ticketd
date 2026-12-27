import type { Meta, StoryObj } from "@storybook/react-vite";
import { useRef, useState } from "react";
import { Button } from "./button";
import {
  FloatingPromptCard,
  type FloatingPromptTone,
} from "./floating-prompt-card";

function ExportPrompt({ tone }: { tone: FloatingPromptTone }) {
  const [open, setOpen] = useState(false);
  const [result, setResult] = useState("");
  const opener = useRef<HTMLButtonElement>(null);
  const failed = tone === "attention";
  return (
    <div className="grid justify-items-center gap-2">
      <Button
        size="sm"
        variant="outline"
        ref={opener}
        onClick={() => {
          setOpen(true);
          setResult("");
        }}
      >
        Show export prompt
      </Button>
      <span role="status">{result}</span>
      {open && (
        <FloatingPromptCard
          tone={tone}
          title={failed ? "Export paused" : "Export ready"}
          reference="T-142"
          description={
            failed
              ? "Free up space before retrying the export."
              : "Release notes are ready to review."
          }
          details={failed ? "The sample folder has no free space." : undefined}
          primaryAction={{
            label: failed ? "Retry" : "Preview",
            onClick: () => {
              setOpen(false);
              setResult(
                failed ? "Export restarted" : "Release notes · 3 changes",
              );
              opener.current?.focus();
            },
          }}
          onDismiss={() => setOpen(false)}
        />
      )}
    </div>
  );
}

const meta = {
  title: "Components/Overlays/FloatingPromptCard",
  component: ExportPrompt,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component: [
          "Offer a persistent announcement with a next action, without moving focus away from ongoing work. Use a status line for a transient result.",
          "Tab into the prompt and press Escape to dismiss it. Close Details first if open. Reserve attention for failures that need intervention. Describe the outcome in words so the dot is optional.",
          "[FloatingPromptCard source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/floating-prompt-card.tsx) · [Production example](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/updates/UpdatePrompt.tsx)",
        ].join("\n\n"),
      },
    },
  },
  args: { tone: "unread" },
  argTypes: {
    tone: {
      control: "inline-radio",
      options: ["unread", "neutral", "attention"],
    },
  },
} satisfies Meta<typeof ExportPrompt>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Announcement: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-floating-prompt-card",
    "intent-persistent-announcement",
    "intent-notification",
  ],
};
export const NeedsAttention: Story = { args: { tone: "attention" } };
