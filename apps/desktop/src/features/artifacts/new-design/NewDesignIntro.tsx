import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { DesignStart } from "@/features/chats/ticket-chat";
import "./new-design.css";

/**
 * One request that fits where New Design was started: the ticket, else the
 * Project. None without either.
 */
function suggestionFor(
  record: DesignStart["design"]["record"],
  project: string | null,
) {
  if (record?.kind === "ticket") return `Design ${record.title}.`;
  const name = record?.title ?? project;
  return name ? `Design the first screens for ${name}.` : null;
}

/** What New Design asks, above the message box. */
export function NewDesignIntro({
  record,
  project,
  empty,
  onSuggest,
}: {
  record: DesignStart["design"]["record"];
  /** The Project of the Chat's folder. */
  project: string | null;
  /** The suggestion shows while the message box is empty. */
  empty: boolean;
  onSuggest: (text: string) => void;
}) {
  const look = record?.kind === "project" ? record.title : project;
  const suggestion = suggestionFor(record, project);
  return (
    <div className="new-design-intro">
      <h2>What would you like to design?</h2>
      <p>
        Start with a few words or add a sketch.
        {look && ` I’ll use the look of ${look}.`}
      </p>
      {empty && suggestion && (
        <button type="button" onClick={() => onSuggest(suggestion)}>
          <DesktopIcon name="ArrowUpRight" size={14} />
          {suggestion}
        </button>
      )}
    </div>
  );
}
