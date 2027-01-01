import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { MappingGroup, StatusMoves } from "@/lib/api/workflow-contract";
import { plural } from "@/lib/format";
import { ColorIcon } from "./StepPanels";

export function StatusMappingRows({
  mappings,
  moves,
  onChange,
  workflowName,
  disabled,
}: {
  mappings: readonly MappingGroup[];
  moves: StatusMoves;
  onChange: (key: string, status: string) => void;
  disabled?: boolean;
  workflowName?: (id: string) => string | undefined;
}) {
  if (!mappings.length) return null;
  return (
    <ul className="wf-mappings" aria-label="Status moves">
      {mappings.map(
        ({ key, source, count, suggested, choices, workflow_id }) => {
          const destination = workflowName?.(workflow_id);
          return (
            <li key={key} className="wf-mapping-row">
              <span className="wf-mapping-source">
                <ColorIcon item={source} />
                <span>{source.name}</span>
                <span className="text-muted-foreground">
                  {plural(count, "ticket")}
                  {destination && ` · ${destination}`}
                </span>
              </span>
              <Select
                disabled={disabled ?? false}
                value={moves[key] ?? suggested.id}
                onValueChange={(next) => onChange(key, next)}
              >
                <SelectTrigger
                  className="wf-mapping-destination"
                  aria-label={`New status for ${source.name}${destination ? ` in ${destination}` : ""}`}
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {choices.map((choice) => (
                    <SelectItem key={choice.id} value={choice.id}>
                      <span className="wf-mapping-choice inline-flex items-center gap-2">
                        <ColorIcon item={choice} />
                        <span>{choice.name}</span>
                      </span>
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </li>
          );
        },
      )}
    </ul>
  );
}

export function selectedStatusMoves(
  groups: readonly MappingGroup[],
  moves: StatusMoves,
) {
  return Object.fromEntries(
    groups.map(({ key, suggested }) => [key, moves[key] ?? suggested.id]),
  );
}
