import { useState } from "react";
import { RadioGroup } from "radix-ui";
import { AgentFace } from "@/features/agents/AgentFace";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { TemplateData } from "./template-file";

// A template's instructions name no other record to open.
const ignore = () => {};

/** What a step says to this Agent, for each step it works at. */
const stepsOf = ({ workflows }: TemplateData, agent: string) =>
  workflows.flatMap((workflow) =>
    workflow.steps.flatMap((step) =>
      typeof step.who === "object" && step.who.agent === agent
        ? [
            {
              workflow: workflow.name,
              step,
              says: step.who.says ?? step.about,
            },
          ]
        : [],
    ),
  );

/** The template's Agents beside what the chosen one is told. */
export function AgentsPart({ data }: { data: TemplateData }) {
  const [chosen, setChosen] = useState(data.agents[0]?.name ?? "");
  const catalog = useHarnessCatalog();
  const agent = data.agents.find(({ name }) => name === chosen);
  if (!agent) return null;
  const app = catalog.find(({ id }) => id === agent.runs_with);
  const appName = app?.name ?? agent.runs_with;
  const steps = stepsOf(data, agent.name);
  return (
    <div className="tpl-papers">
      <RadioGroup.Root
        className="tpl-paper-list q-scroll"
        aria-label="Agents"
        value={chosen}
        onValueChange={setChosen}
      >
        {data.agents.map(({ name, role, picture }) => (
          <RadioGroup.Item
            key={name}
            value={name}
            className="tpl-paper-row tpl-agent-row"
          >
            <AgentFace agent={{ id: name, avatar: picture ?? "" }} size={28} />
            <span>
              {name}
              <small>{role}</small>
            </span>
          </RadioGroup.Item>
        ))}
      </RadioGroup.Root>
      <div
        className="tpl-sheet-body q-scroll"
        tabIndex={0}
        role="region"
        aria-label={`What ${agent.name} is told`}
      >
        <p className="tpl-paper-line">
          {agent.runs_with && (
            <span className="tpl-runs">
              <HarnessMark
                harness={agent.runs_with}
                name={appName}
                decorative
              />
              {appName}
            </span>
          )}
        </p>
        <MarkdownDocument source={agent.instructions} select={ignore} />
        {steps.length > 0 && (
          <section className="tpl-told">
            <h3>At its steps</h3>
            <dl>
              {steps.map(({ workflow, step, says }) => (
                <div key={`${workflow}/${step.name}`}>
                  <dt>
                    <StatusIcon
                      status={step.kind}
                      color={step.color}
                      decorative
                    />
                    {step.name}
                    <small>{workflow}</small>
                  </dt>
                  {says && <dd>{says}</dd>}
                </div>
              ))}
            </dl>
          </section>
        )}
      </div>
    </div>
  );
}
