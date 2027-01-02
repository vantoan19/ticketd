import type { CSSProperties } from "react";
import { AgentFace } from "@/features/agents/AgentFace";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { COVER_ART, type CoverArt, type CoverStop } from "./covers";
import { holderOf, type Template, type TemplateStep } from "./template-file";

/** A template without its own drawing gets a straight way through its Agents. */
function plainArt({ data }: Template): CoverArt {
  const faces = data.agents.slice(0, 3);
  const stop = (index: number) => {
    const at = index / (faces.length + 1);
    return { x: ((1.1 + 8.3 * at) / 12) * 100, y: 50, at };
  };
  return {
    line: "M1.1 3H9.4",
    thingAt: "",
    thing: "",
    stops: [
      { ...stop(0), who: "you" },
      ...faces.map((agent, index): CoverStop => ({
        ...stop(index + 1),
        who: "agent",
        face: agent.picture ?? agent.name,
      })),
      { ...stop(faces.length + 1), who: "you", done: true },
    ],
  };
}

/** The stop where a ticket stands when it is at one step of the example. */
function stopOf(
  art: CoverArt,
  template: Template,
  steps: readonly TemplateStep[],
  at: number,
): number {
  const step = steps[at];
  const last = art.stops.length - 1;
  if (!step) return 0;
  if (step.kind === "Done") return last;
  const name = holderOf(steps, at);
  if (name) {
    const picture = template.data.agents.find(
      (agent) => agent.name === name,
    )?.picture;
    const found = art.stops.findIndex(
      (stop) => stop.face === (picture ?? name),
    );
    if (found >= 0) return found;
  }
  // You, before any Agent, are where the line starts; after one, where it ends.
  if (step.who === "you")
    return steps.slice(0, at).some((_, index) => holderOf(steps, index))
      ? last
      : 0;
  return at === 0 ? 0 : stopOf(art, template, steps, at - 1);
}

/**
 * The drawing of a template's way from you, through its Agents, back to you.
 * With `ticket`, it follows one ticket: the line is filled, and the drawing at
 * its end made, only as far as the ticket has come.
 */
export function RouteArt({
  template,
  ticket,
}: {
  template: Template;
  ticket?: { steps: readonly TemplateStep[]; at: number };
}) {
  const art = COVER_ART[template.id] ?? plainArt(template);
  const now = ticket
    ? stopOf(art, template, ticket.steps, ticket.at)
    : undefined;
  const here = now === undefined ? 1 : (art.stops[now]?.at ?? 1);
  const done = !ticket || ticket.steps[ticket.at]?.kind === "Done";
  return (
    <span
      className="route"
      data-tag-color={template.data.color}
      data-made={here === 1 || undefined}
      data-moving={ticket ? true : undefined}
      style={{ "--here": here } as CSSProperties}
      aria-hidden="true"
    >
      <svg viewBox="0 0 12 6" fill="none" focusable="false">
        <g className="route-line">
          {art.branches?.map((branch) => (
            <path key={branch} d={branch} />
          ))}
          <path d={art.line} />
        </g>
        <path className="route-done" d={art.line} pathLength="1" />
        {ticket && (
          <g
            className="route-ticket"
            style={{ offsetPath: `path("${art.line}")` }}
          >
            <path d="M-.42 -.27H.42V-.09A.1.1 0 0 0 .42 .09V.27H-.42V.09A.1.1 0 0 0 -.42 -.09Z" />
          </g>
        )}
        {art.thing && (
          <g
            className="route-thing"
            transform={art.thingAt}
            // Fixed drawings from covers.ts, never text from a template file.
            dangerouslySetInnerHTML={{ __html: art.thing }}
          />
        )}
      </svg>
      {art.stops.map((stop, index) => (
        <span
          key={`${stop.x}:${stop.y}`}
          className="route-stop"
          data-who={stop.who}
          data-now={index === now || undefined}
          style={{ left: `${stop.x}%`, top: `${stop.y}%` }}
        >
          {stop.who === "agent" ? (
            <AgentFace
              agent={{ id: stop.face ?? "", avatar: stop.face ?? "" }}
              size={28}
              tinted={false}
            />
          ) : (
            <DesktopIcon name="UserRound" />
          )}
          {stop.done && done && (
            <i className="route-check">
              <DesktopIcon name="Check" />
            </i>
          )}
        </span>
      ))}
    </span>
  );
}
