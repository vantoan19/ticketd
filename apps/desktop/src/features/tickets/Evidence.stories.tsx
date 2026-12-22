import type { Meta, StoryObj } from "@storybook/react-vite";
import type { Evidence } from "@/lib/api/client";
import { EvidenceValue } from "./Evidence";
import {
  EvidenceVersionsTimeline,
  EvidenceVersionsTrigger,
} from "./EvidenceHistory";
import { evidenceIcons, typeNames } from "./evidence-model";
import { useEvidenceHistory } from "./use-evidence-history";

const checked = "2026-06-08T10:12:00Z";
const previous = "2026-06-08T10:00:00Z";
const outcomes = {
  passed: "Passed · Focus returned to the selected document.",
  failed: "Failed · Focus moved to the start of the page.",
};
function EvidenceSample({
  kind,
  outcome,
  history,
}: {
  kind: "verification" | "commit";
  outcome: keyof typeof outcomes;
  history: boolean;
}) {
  const versions = useEvidenceHistory();
  const isCheck = kind === "verification";
  const name = isCheck ? "Keyboard checks" : "Reviewed commit";
  const item: Evidence = {
    id: "keyboard",
    name,
    kind,
    created_at: previous,
    updated_at: checked,
    editing_agent: "codex",
    value: isCheck
      ? outcomes[outcome]
      : "5eaf0125f98a38343901e156cd7a5a264617dff3",
    versions: history
      ? [
          {
            id: "prior",
            name,
            kind,
            editing_agent: "codex",
            updated_at: previous,
            value: isCheck
              ? outcomes[outcome === "passed" ? "failed" : "passed"]
              : "514a7604a98d38843901e156cd7a5a264617dff3",
          },
        ]
      : [],
  };
  const Icon = evidenceIcons[kind];
  return (
    <div className="mx-auto max-w-2xl">
      <div className="evidence-item">
        <span
          role="img"
          className="evidence-kind-icon"
          aria-label={typeNames[kind]}
        >
          <Icon aria-hidden />
        </span>
        <div className="evidence-item-name">
          <div className="evidence-item-title">
            <strong className="truncate">{item.name}</strong>
            <EvidenceVersionsTrigger item={item} history={versions} />
          </div>
        </div>
        <EvidenceValue item={item} sources={[]} onOpenFailed={() => {}} />
      </div>
      <EvidenceVersionsTimeline history={versions} item={item} />
    </div>
  );
}

const meta = {
  title: "Product Components/Evidence",
  component: EvidenceSample,
  tags: ["autodocs"],
  args: { kind: "verification", outcome: "passed", history: true },
  argTypes: {
    kind: { control: "inline-radio", options: ["verification", "commit"] },
    outcome: {
      control: "inline-radio",
      options: ["passed", "failed"],
      if: { arg: "kind", eq: "verification" },
    },
  },
  parameters: {
    docs: {
      description: {
        component: [
          "Use EvidenceValue to show what a check proved or which revision was reviewed. State the outcome and the observed behavior in words. A check icon alone only identifies the evidence type.",
          "For a correction keep the earlier result. Focus the versions button and press Enter or Space to compare the current value with its history. The button disappears when a record has no prior versions.",
          "Use Activity for the reasoning behind a change. Keep evidence concise so people can scan the result before opening the details.",
          "When saving evidence can be retried, keep the chosen type, name and value in the dialog. Retry submits those same fields.",
          "[Evidence source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/Evidence.tsx) · [Version history](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/EvidenceHistory.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof EvidenceSample>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Verification: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-evidence",
    "intent-verification",
    "intent-evidence-history",
  ],
};
export const Regression: Story = { args: { outcome: "failed" } };
export const Commit: Story = { args: { kind: "commit", history: false } };
