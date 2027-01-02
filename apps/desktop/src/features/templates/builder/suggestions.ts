/** What the builder's Chat can be asked for, from what the draft holds. */
import type { DesktopIconName } from "@/components/ui/desktop-icon";
import { same, type Draft } from "./draft-model";

export type Suggested = { words: string; icon: DesktopIconName };

export function suggestions(draft: Draft): Suggested[] {
  if (!draft.types.length && !draft.workflows.length)
    return [
      { words: "Evening classes at a print studio", icon: "Palette" },
      { words: "A report for the board every month", icon: "Presentation" },
      { words: "Renovating our kitchen", icon: "Wrench" },
    ];
  const bugs = draft.types.some(({ name }) => same(name, "Bug"));
  const environment = draft.fields.some(({ name }) =>
    same(name, "Environment"),
  );
  return [
    ...(bugs && !environment
      ? [
          {
            words: "Add an Environment field",
            icon: "SlidersHorizontal",
          } as const,
        ]
      : []),
    {
      words: bugs ? "Ask me before shipping" : "Ask me before sharing",
      icon: "Hand",
    },
    ...(draft.agents.length > 1
      ? [{ words: "Use one Agent", icon: "Bot" } as const]
      : []),
  ];
}
