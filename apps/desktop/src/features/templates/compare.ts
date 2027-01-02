import { plural } from "@/lib/format";
import {
  countParts,
  holderOf,
  workflowOf,
  type Template,
} from "./template-file";

const PARTS = [
  ["workflows", "workflow"],
  ["fields", "field"],
  ["tags", "tag"],
  ["instructions", "instruction"],
  ["agents", "Agent"],
] as const;

/** What one side of the comparison says about a template. */
export function sideOf(template: Template) {
  const { data } = template;
  const example = data.examples[0];
  const workflow = workflowOf(template, example?.type);
  const steps = workflow?.steps ?? [];
  const holders = [
    ...new Set(steps.flatMap((_, at) => holderOf(steps, at) ?? [])),
  ];
  const mine = steps.filter((step) => step.who === "you");
  const review = mine.find((step) => step.kind === "In review") ?? mine.at(-1);
  const counts = countParts(template);
  return {
    // Each count stays on one line with its word.
    alsoAdds: PARTS.filter(([part]) => counts[part])
      .map(([part, word]) => plural(counts[part], word).replace(" ", "\u00a0"))
      .join(" · "),
    example: example && {
      title: example.title,
      way: workflow
        ? `${workflow.name} · ${plural(steps.length, "step")}`
        : undefined,
      proof: example.result?.proof,
    },
    holders: holders.map((name) => ({
      id: name,
      avatar: data.agents.find((agent) => agent.name === name)?.picture ?? "",
    })),
    you: mine.length > 0,
    decide: review?.about,
  };
}
