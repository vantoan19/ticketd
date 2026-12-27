import type { Meta, StoryObj } from "@storybook/react-vite";
import { useArgs } from "storybook/preview-api";
import { Comparison, type ComparisonSettings } from "./Comparison";

const meta = {
  title: "Scenario Patterns/Compare",
  tags: ["autodocs"],
  parameters: {
    layout: "fullscreen",
    docs: {
      description: {
        component: [
          "Review prepared variations of the same ticket queue. The current and proposed pair is an illustration from this checkout. Both panes use the same width, synthetic records, state and selection. Use Opposite themes to invert the second pane.",
          "The toolbar changes the enclosing viewport. Pane width changes both examples inside it. They stack when the canvas is narrow. Use Storybook’s Copy story link to share the selected pair, controls, theme, motion and viewport. Zoom and full screen are local viewing aids.",
          "[Item source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/item.tsx) · [Production ticket list](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/TicketList.tsx)",
        ].join("\n\n"),
      },
    },
  },
  args: {
    width: 390,
    opposite: false,
    content: "normal",
    state: "ready",
    selected: "",
    pairing: "review",
  },
  argTypes: {
    pairing: {
      table: { disable: true },
      options: ["review", "alternatives", "guidance"],
    },
    selected: { table: { disable: true } },
    width: { control: { type: "range", min: 280, max: 1440, step: 10 } },
    content: { control: "select", options: ["normal", "long", "many"] },
    state: {
      control: "select",
      options: ["ready", "loading", "empty", "failure"],
    },
    opposite: { control: "boolean" },
  },
  render: function Review(args) {
    const [, change, reset] = useArgs<ComparisonSettings>();
    return <Comparison {...args} change={change} reset={() => reset()} />;
  },
} satisfies Meta<ComparisonSettings>;
export default meta;
type Story = StoryObj<ComparisonSettings>;

export const CurrentAndProposed: Story = {
  tags: ["experimental"],
  args: { content: "long" },
};
export const Alternatives: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-compare",
    "intent-side-by-side",
    "intent-review-variants",
  ],
  args: { pairing: "alternatives" },
};
export const RecommendedAndUndesirable: Story = {
  tags: ["counterexample"],
  args: { pairing: "guidance", content: "long" },
};
