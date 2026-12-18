import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import type { FailureDescription } from "@/lib/api/describe-failure";
import {
  FailureAlert,
  FailureCaption,
  FailureDetails,
  FailureState,
} from "./failure-alert";
import { Alert, AlertTitle, AlertDescription, AlertActions } from "./alert";
import { Button } from "./button";

function Recovery({
  surface,
  compact,
}: {
  surface: "region" | "action" | "caption";
  compact: boolean;
}) {
  const [recovered, setRecovered] = useState(false);
  const reading = surface === "region";
  const failure: FailureDescription = {
    code: "offline",
    title: reading ? "Couldn't load the report" : "Couldn't save the report",
    sentence: reading
      ? "The connection dropped. Try again."
      : "The connection dropped. Your draft is still here.",
    details: reading
      ? "read_timeout • weekly-review.md"
      : "write_timeout • weekly-review.md",
    action: "retry",
  };
  const retry = () => setRecovered(true);
  return (
    <div className="w-md max-w-full">
      {recovered ? (
        <Alert role="status" presentation="card">
          <AlertTitle>{reading ? "Report loaded" : "Report saved"}</AlertTitle>
          <AlertDescription>Weekly review is up to date.</AlertDescription>
          <AlertActions>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setRecovered(false)}
            >
              Replay failure
            </Button>
          </AlertActions>
        </Alert>
      ) : reading ? (
        <FailureState
          size={compact ? "inline" : "block"}
          failure={failure}
          onRetry={retry}
        />
      ) : surface === "caption" ? (
        <FailureCaption failure={failure} onRetry={retry} />
      ) : (
        <FailureAlert
          size={compact ? "compact" : "default"}
          failure={failure}
          onRetry={retry}
        />
      )}
    </div>
  );
}

const meta = {
  title: "Components/Failures and alerts",
  component: Recovery,
  subcomponents: {
    FailureAlert,
    FailureState,
    FailureCaption,
    FailureDetails,
    Alert,
    AlertTitle,
    AlertDescription,
    AlertActions,
  },
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Required — explain what failed, preserve the draft and offer Retry only when it can help. Keep diagnostics behind Details. Default — use FailureState for a missing region, FailureAlert beside an action and a caption in a tight space. Reserve status for calm updates. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/failure-alert.tsx) · [Related example](./?path=/story/components-empty-state--no-matches)",
      },
    },
  },
  args: { surface: "region", compact: false },
  argTypes: {
    surface: { options: ["region", "action", "caption"], control: "radio" },
  },
} satisfies Meta<typeof Recovery>;
export default meta;
type Story = StoryObj<typeof meta>;
export const LoadFailure: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-failure-alert",
    "intent-alert",
    "intent-error",
    "intent-retry",
    "intent-failure-state",
  ],
};
export const ActionFailure: Story = { args: { surface: "action" } };
export const Caption: Story = { args: { surface: "caption" } };
export const Attention: Story = {
  render: () => (
    <Alert tone="attention" presentation="callout" role="status">
      <AlertTitle>Updates paused</AlertTitle>
      <AlertDescription>Reconnect to see recent changes.</AlertDescription>
    </Alert>
  ),
};
