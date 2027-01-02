import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { MappingGroup, StatusMoves } from "@/lib/api/workflow-contract";
import { plural } from "@/lib/format";
import { ColorIcon } from "./StepPanels";

export function StatusMappingRows({
  mappings,
  moves,
  onChange,
  workflowName,
  sharedDestination = false,
}: {
  mappings: readonly MappingGroup[];
  moves: StatusMoves;
  onChange: (key: string, status: string) => void;
  workflowName?: (id: string) => string | undefined;
  /** The owner already names the one workflow every row goes to. */
  sharedDestination?: boolean;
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
              </span>
              <span className="wf-mapping-count">
                {plural(count, "ticket")}
                {destination && !sharedDestination && ` · ${destination}`}
              </span>
              <DesktopIcon name="ArrowRight" size={14} />
              <Select
                value={moves[key] ?? suggested.id}
                onValueChange={(next) => onChange(key, next)}
              >
                <SelectTrigger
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
