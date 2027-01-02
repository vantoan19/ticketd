import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import { ColorIcon } from "@/features/workflow/StepPanels";
import type { TicketType } from "@/lib/api/ticket-types";
import type { MappingGroup, StatusMoves } from "@/lib/api/workflow-contract";
import { plural } from "@/lib/format";

export type YourType = {
  name: string;
  mine: TicketType;
  /** The template's workflow it could take. */
  workflow: string;
  /** The workflow it follows now. */
  current: string;
  count: number;
  taken: boolean;
  /** Fields it would also ask for. */
  asks: string[];
};

const words = new Intl.ListFormat("en-US");

/**
 * Your types that the template also has: which workflow each follows and, for
 * one that takes the new workflow, where its tickets go.
 */
export function TypesTable({
  types,
  mappings,
  moves,
  onTake,
  onMove,
}: {
  types: readonly YourType[];
  mappings: readonly MappingGroup[];
  moves: StatusMoves;
  onTake: (name: string, taken: boolean) => void;
  onMove: (key: string, status: string) => void;
}) {
  const placed = new Set<string>();
  return (
    <ul className="tpl-takes" aria-label="Which workflow your types follow">
      {types.map((type) => {
        // A mapping key is the workflow's name in lower case, then the status
        // it moves from. Two types that take one workflow share its rows.
        const prefix = `${type.workflow.trim().toLowerCase()}:`;
        const own = type.taken
          ? mappings.filter(
              ({ key }) => !placed.has(key) && key.startsWith(prefix),
            )
          : [];
        own.forEach(({ key }) => placed.add(key));
        return (
          <TypeRows
            key={type.name}
            type={type}
            mappings={own}
            moves={moves}
            onTake={onTake}
            onMove={onMove}
          />
        );
      })}
    </ul>
  );
}

function TypeRows({
  type,
  mappings,
  moves,
  onTake,
  onMove,
}: {
  type: YourType;
  mappings: readonly MappingGroup[];
  moves: StatusMoves;
  onTake: (name: string, taken: boolean) => void;
  onMove: (key: string, status: string) => void;
}) {
  return (
    <>
      <li>
        <span>
          <TicketTypeMark type={type.mine} />
          <small>{plural(type.count, "ticket")}</small>
        </span>
        <DesktopIcon name="ArrowRight" size={14} />
        <Select
          value={type.taken ? "new" : "keep"}
          onValueChange={(value) => onTake(type.name, value === "new")}
        >
          <SelectTrigger size="compact" aria-label={`Workflow of ${type.name}`}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="keep">{type.current}, as now</SelectItem>
            <SelectItem value="new">{type.workflow}</SelectItem>
          </SelectContent>
        </Select>
      </li>
      {mappings.map(({ key, source, count, suggested, choices }) => (
        <li key={key} className="tpl-move">
          <span>
            <ColorIcon item={source} />
            <span>{source.name}</span>
            <small>{plural(count, "ticket")}</small>
          </span>
          <DesktopIcon name="ArrowRight" size={14} />
          <Select
            value={moves[key] ?? suggested.id}
            onValueChange={(next) => onMove(key, next)}
          >
            <SelectTrigger
              size="compact"
              aria-label={`${type.name} tickets at ${source.name} go to`}
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {choices.map((choice) => (
                <SelectItem key={choice.id} value={choice.id}>
                  <span className="inline-flex items-center gap-2">
                    <ColorIcon item={choice} />
                    <span>{choice.name}</span>
                  </span>
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </li>
      ))}
      {type.taken && type.asks.length > 0 && (
        <li className="tpl-move tpl-asks">
          <span>
            <DesktopIcon name="SlidersHorizontal" size={14} />
            {type.name} also asks for {words.format(type.asks)}
          </span>
        </li>
      )}
    </>
  );
}
