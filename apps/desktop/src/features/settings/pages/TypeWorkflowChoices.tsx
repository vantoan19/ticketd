import { useId } from "react";
import { RadioGroup } from "radix-ui";
import { StepStrip } from "@/features/workflow/WorkflowDirectory";
import type { visibleSteps } from "@/features/workflow/steps";

/** The workflows a new type can follow, each with its steps. */
export function TypeWorkflowChoices({
  choices,
  value,
  disabled,
  onChange,
}: {
  choices: readonly {
    id: string;
    name: string;
    steps?: ReturnType<typeof visibleSteps>;
  }[];
  value: string;
  disabled: boolean;
  onChange: (id: string) => void;
}) {
  const id = useId();
  return (
    <div className="grid gap-2">
      <span id={id} className="text-sm font-medium">
        Follows
      </span>
      <RadioGroup.Root
        aria-labelledby={id}
        className="type-follows"
        value={value}
        disabled={disabled}
        onValueChange={onChange}
      >
        {choices.map((choice) => (
          <RadioGroup.Item
            key={choice.id}
            value={choice.id}
            aria-label={choice.name}
            className="type-follow"
          >
            <span className="type-follow-mark" aria-hidden="true" />
            <span className="grid gap-1">
              <span>{choice.name}</span>
              {choice.steps && (
                <StepStrip name={choice.name} steps={choice.steps} />
              )}
            </span>
          </RadioGroup.Item>
        ))}
      </RadioGroup.Root>
    </div>
  );
}
