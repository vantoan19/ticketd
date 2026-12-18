import type { Meta, StoryObj } from "@storybook/react-vite";
import { TokenBrowser } from "./TokenBrowser";

const meta = {
  title: "Foundations/Token reference",
  component: TokenBrowser,
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof TokenBrowser>;
export default meta;
export const TokenReference: StoryObj<typeof meta> = {
  name: "Token reference",
  tags: [
    "canonical",
    "manifest",
    "intent-design-tokens",
    "intent-color-and-type",
    "intent-spacing-and-sizing",
    "intent-elevation",
    "intent-iconography",
    "intent-typography",
    "intent-borders",
    "intent-theme",
    "intent-motion",
  ],
};
