/** The three ways to start that a saved Agent offers, on its Overview and in its Chat. */
import type { DesktopIconName } from "@/components/ui/desktop-icon";

export type AgentIdea = {
  label: string;
  icon: DesktopIconName;
  /** Put in the composer, unsent, for the person to finish. */
  prompt: string;
};

export const AGENT_IDEAS: readonly AgentIdea[] = [
  {
    label: "Review a spec",
    icon: "TextQuote",
    prompt: "What could go wrong with this spec? ",
  },
  {
    label: "Find a decision",
    icon: "Search",
    prompt: "Find the decision about ",
  },
  {
    label: "Teach a preference",
    icon: "BookBookmark",
    prompt: "Remember to ",
  },
];
