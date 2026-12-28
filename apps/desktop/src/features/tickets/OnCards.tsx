import { ChoiceList } from "@/components/ui/choice-list";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { client, type ProjectField } from "@/lib/api/client";
import { failureText } from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import { FIELD_ICONS } from "./field-look";

/** The Display menu's choice of which fields a Project's cards show. */
export function OnCards({
  project,
  fields,
  onError,
}: {
  project: string;
  fields: readonly ProjectField[];
  onError: (message: string) => void;
}) {
  const wrote = useWrote();
  const chosen = fields.filter((field) => field.on_cards);
  const names = chosen.map(({ name }) => name).join(", ") || "None";
  function toggle(id: string) {
    const on = !chosen.some((field) => field.id === id);
    client
      .setProjectFieldOnCards(project, id, on)
      .then(() => wrote())
      .catch((reason: unknown) =>
        onError(failureText(reason, "change what cards show")),
      );
  }
  return (
    <>
      <span aria-hidden="true">On cards</span>
      <Popover>
        <PopoverTrigger asChild>
          <button
            type="button"
            className="ui-select ui-picker display-pick"
            aria-label={`On cards: ${names}`}
          >
            <span className="truncate">{names}</span>
            <DesktopIcon name="ChevronDown" size={14} />
          </button>
        </PopoverTrigger>
        <PopoverContent
          align="end"
          variant="list"
          data-choices=""
          aria-label="Fields on cards"
        >
          <ChoiceList
            label="Fields on cards"
            autoFocus={false}
            selected={chosen.map(({ id }) => id)}
            groups={fields.map((field) => ({
              value: field.id,
              label: field.name,
              icon: <DesktopIcon name={FIELD_ICONS[field.type]} size={14} />,
            }))}
            onSelect={toggle}
          />
        </PopoverContent>
      </Popover>
    </>
  );
}
