import type { Meta, StoryObj } from "@storybook/react-vite";
import { useId } from "react";
import { Card, CardHeader, CardBody, CardFooter } from "./card";
import { Disclosure, Clamp } from "./disclosure";
import { ManagementPage, PageHeader } from "./page-header";
import { SectionHeader } from "./section-header";
import { Steps, Step } from "./steps";

function SetupGuide({
  surface,
  steps,
  disclosure,
  layout,
}: {
  surface:
    | "default"
    | "summary"
    | "well"
    | "slot"
    | "lift"
    | "board"
    | "triage"
    | "composer";
  steps: "default" | "settings";
  disclosure: "standard" | "caption" | "gutter";
  layout: "default" | "centered" | "guide";
}) {
  const id = useId();
  return (
    <ManagementPage layout={layout} aria-labelledby={id}>
      <PageHeader
        title="Workspace setup"
        titleId={id}
        lede="Prepare a shared workspace for the release team."
      />
      <Card variant={surface}>
        <CardHeader>
          <SectionHeader title="Getting started" count={2} level={2} />
        </CardHeader>
        <CardBody>
          <Steps label="Workspace setup steps" variant={steps}>
            <Step
              state="done"
              title="Choose a workspace"
              description="Release team selected."
            />
            <Step
              state="current"
              title="Review access"
              description="Current step"
            >
              <Disclosure
                label="Access requirements"
                closeOnEscape
                {...(disclosure === "standard" ? {} : { variant: disclosure })}
              >
                <Clamp lines={2}>
                  Check that everyone on the release team can open the project
                  and read its documents. Ask the owner to update access if a
                  reviewer cannot see the release plan. When the list is
                  complete, share the notes with the team.
                </Clamp>
              </Disclosure>
            </Step>
          </Steps>
        </CardBody>
        <CardFooter>1 of 2 steps complete</CardFooter>
      </Card>
    </ManagementPage>
  );
}

const meta = {
  title: "Components/Layout/Management page",
  component: SetupGuide,
  tags: ["autodocs"],
  args: {
    surface: "default",
    steps: "default",
    layout: "default",
    disclosure: "standard",
  },
  argTypes: {
    surface: {
      control: "select",
      options: [
        "default",
        "summary",
        "well",
        "slot",
        "lift",
        "board",
        "triage",
        "composer",
      ],
    },
    steps: { control: "inline-radio", options: ["default", "settings"] },
    layout: {
      control: "inline-radio",
      options: ["default", "centered", "guide"],
    },
    disclosure: {
      control: "inline-radio",
      options: ["standard", "caption", "gutter"],
    },
  },
  parameters: {
    layout: "padded",
    docs: {
      description: {
        component: [
          "Use a PageHeader and a single Card for a bounded task. Put the count in SectionHeader, instructions in CardBody and a quiet summary in CardFooter. Avoid framing every step separately.",
          "Use the tray-sized CardFooter below an inset sheet when its edge already divides the report from the actions. Keep leading utilities and trailing decisions in their slots so both groups wrap naturally.",
          "Use Steps for ordered work. Label the current step in words. Keep prerequisites behind one Disclosure, with Clamp for text that wraps beyond the chosen lines. Enter or Space opens it. Escape returns focus to the trigger.",
          "[Page header](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/page-header.tsx) · [Card](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/card.tsx) · [Steps](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/steps.tsx) · [Disclosure](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/disclosure.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof SetupGuide>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Setup: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-page-header",
    "intent-card",
    "intent-section-header",
    "intent-disclosure",
    "intent-clamp",
    "intent-steps",
  ],
};
export const Settings: Story = {
  args: { steps: "settings", layout: "centered", disclosure: "caption" },
};
