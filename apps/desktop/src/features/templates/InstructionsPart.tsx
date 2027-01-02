import { useState } from "react";
import { RadioGroup } from "radix-ui";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import type { TemplateData } from "./template-file";

const ignore = () => {};

/** Who reads an instruction, as its file says. */
function readFor(target: string | undefined) {
  const all = !target || ["every ticket", "all"].includes(target.toLowerCase());
  return all ? "Read for every ticket." : `Read for ${target} tickets.`;
}

/** The template's instructions beside what the chosen one says. */
export function InstructionsPart({ data }: { data: TemplateData }) {
  const [chosen, setChosen] = useState(data.instructions[0]?.name ?? "");
  const instruction = data.instructions.find(({ name }) => name === chosen);
  if (!instruction) return null;
  return (
    <div className="tpl-papers">
      <RadioGroup.Root
        className="tpl-paper-list q-scroll"
        aria-label="Instructions"
        value={chosen}
        onValueChange={setChosen}
      >
        {data.instructions.map(({ name }) => (
          <RadioGroup.Item key={name} value={name} className="tpl-paper-row">
            <DesktopIcon name="FileText" size={16} />
            {name}
          </RadioGroup.Item>
        ))}
      </RadioGroup.Root>
      <div
        className="tpl-sheet-body q-scroll"
        tabIndex={0}
        role="region"
        aria-label={instruction.name}
      >
        <p className="tpl-paper-line">{readFor(instruction.read_for)}</p>
        <MarkdownDocument source={instruction.body} select={ignore} />
      </div>
    </div>
  );
}
