import type { Meta, StoryObj } from "@storybook/react-vite";
import { ReportPreferences } from "./ReportPreferences";
import { ReportManager } from "./ReportManager";

const meta = {
  title: "Layout Patterns/Management and settings",
  tags: ["autodocs"],
  parameters: {
    layout: "padded",
    docs: {
      description: {
        component:
          "Required — keep the page scrollable inside its pane, with the page title and controls reachable at narrow widths. Default — management uses a left-aligned column up to 960px. Settings uses a centered column up to 704px with a sticky panel bar. Flexible — resize to wrap header actions or open the Settings sections sheet. [Page structure](https://github.com/vantoan19/ticketd/blob/main/docs/design/components.md)",
      },
    },
  },
} satisfies Meta;
export default meta;

export const Management: StoryObj = {
  tags: [
    "canonical",
    "manifest",
    "intent-management-page",
    "intent-management-layout",
  ],
  render: () => <ReportManager start="create" failDelete={false} />,
  parameters: {
    docs: {
      description: {
        story:
          "Put the primary action in PageHeader. Follow it with the collection and move focus back to the opener after [editing a record](./?path=/story/scenario-patterns-records--edit).",
      },
    },
  },
};
export const Settings: StoryObj = {
  tags: [
    "canonical",
    "manifest",
    "intent-settings-page",
    "intent-settings-layout",
  ],
  render: () => <ReportPreferences conflict={false} />,
  parameters: {
    docs: {
      description: {
        story:
          "Group related controls by task. Edit the byline, scroll to Content and return without losing the [inline draft](./?path=/story/interaction-patterns-record-settings--inline).",
      },
    },
  },
};
