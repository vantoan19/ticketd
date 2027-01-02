import { AgentFace } from "@/features/agents/AgentFace";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { COVER_ART, type CoverArt, type CoverStop } from "./covers";
import type { Template } from "./template-file";

/** A template without its own drawing gets a straight way through its Agents. */
function plainArt({ data }: Template): CoverArt {
  const faces = data.agents.slice(0, 3);
  const at = (index: number) =>
    ((1.1 + (8.3 * index) / (faces.length + 1)) / 12) * 100;
  return {
    line: "M1.1 3H9.4",
    thingAt: "",
    thing: "",
    stops: [
      { x: at(0), y: 50, who: "you" },
      ...faces.map((agent, index): CoverStop => ({
        x: at(index + 1),
        y: 50,
        who: "agent",
        face: agent.picture ?? agent.name,
      })),
      { x: at(faces.length + 1), y: 50, who: "you", done: true },
    ],
  };
}

/** The drawing of a template's way from you, through its Agents, back to you. */
export function RouteArt({ template }: { template: Template }) {
  const art = COVER_ART[template.id] ?? plainArt(template);
  return (
    <span
      className="route"
      data-tag-color={template.data.color}
      data-made="true"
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
        {art.thing && (
          <g
            className="route-thing"
            transform={art.thingAt}
            // Fixed drawings from covers.ts, never text from a template file.
            dangerouslySetInnerHTML={{ __html: art.thing }}
          />
        )}
      </svg>
      {art.stops.map((stop) => (
        <span
          key={`${stop.x}:${stop.y}`}
          className="route-stop"
          data-who={stop.who}
          style={{ left: `${stop.x}%`, top: `${stop.y}%` }}
        >
          {stop.who === "agent" ? (
            <AgentFace
              agent={{ id: stop.face ?? "", avatar: stop.face ?? "" }}
              size={28}
            />
          ) : (
            <DesktopIcon name="UserRound" />
          )}
          {stop.done && (
            <i className="route-check">
              <DesktopIcon name="Check" />
            </i>
          )}
        </span>
      ))}
    </span>
  );
}
