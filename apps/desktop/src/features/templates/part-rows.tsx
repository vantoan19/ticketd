import type { ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FIELD_ICONS } from "@/features/tickets/field-look";
import { TicketTypeMark } from "@/features/ticket-types/TicketTypeMark";
import type { FieldType } from "@/lib/api/client";
import type { TemplateData } from "./template-file";

export type PartRow = {
  key: string;
  mark?: ReactNode;
  body: ReactNode;
  end?: ReactNode;
};

const list = new Intl.ListFormat("en-US");
const lowerFirst = (words: string) =>
  words.charAt(0).toLowerCase() + words.slice(1);
const upperFirst = (words: string) =>
  words.charAt(0).toUpperCase() + words.slice(1);

/** What a new ticket is asked for: the headings its description starts with. */
function asks(description: string | undefined) {
  const headings = [...(description ?? "").matchAll(/^#{1,6} +(.+)$/gm)].map(
    ([, heading]) => lowerFirst(heading!.trim()),
  );
  return headings.length ? `Asks for: ${upperFirst(headings.join(", "))}.` : "";
}

const FIELD_KINDS: Record<string, string> = {
  text: "Text",
  number: "Number",
  date: "Date",
  link: "Link",
  checkbox: "Checkbox",
};

function Chips({
  entries,
}: {
  entries: readonly (readonly [string, string | undefined])[];
}) {
  return (
    <span className="tpl-chips tpl-row-chips">
      {entries.map(([name, color]) => (
        <span key={name} className="tpl-chip">
          <span className="tpl-chip-mark" aria-hidden="true">
            <i data-color={color} />
          </span>
          {name}
        </span>
      ))}
    </span>
  );
}

export function typeRows({ types }: TemplateData): PartRow[] {
  return types.map((type) => ({
    key: type.name,
    body: (
      <>
        <b>
          <TicketTypeMark
            type={{
              id: type.name,
              name: type.name,
              icon: type.icon ?? "shapes",
              color: type.color ?? "neutral",
            }}
          />
        </b>
        <p>
          {type.about}
          <small>
            {[
              asks(type.starting_description),
              type.agent && `New ones go to ${type.agent}`,
            ]
              .filter(Boolean)
              .join(" ")}
          </small>
        </p>
      </>
    ),
    end: (
      <span className="tpl-row-end">
        {type.workflow}
        <small>{type.fields.join(", ")}</small>
      </span>
    ),
  }));
}

export function fieldRows({ fields, types }: TemplateData): PartRow[] {
  return fields.map((field) => {
    const on = types
      .filter((type) => type.fields.includes(field.name))
      .map((type) => type.name);
    return {
      key: field.name,
      mark: (
        <DesktopIcon
          name={FIELD_ICONS[field.type as FieldType] ?? "Type"}
          size={16}
        />
      ),
      body: (
        <>
          <b>{field.name}</b>
          {on.length > 0 && <p>On {list.format(on)}</p>}
        </>
      ),
      end: field.options ? (
        <Chips entries={Object.entries(field.options)} />
      ) : (
        <span className="tpl-row-end">
          <small>{FIELD_KINDS[field.type] ?? field.type}</small>
        </span>
      ),
    };
  });
}

export function tagRows({ tags }: TemplateData): PartRow[] {
  const groups = new Map<string, typeof tags>();
  for (const tag of tags) {
    const group = tag.one_of ?? "";
    groups.set(group, [...(groups.get(group) ?? []), tag]);
  }
  // The groups first, then the tags that can be picked together.
  return [...groups]
    .sort(([a], [b]) => Number(!a) - Number(!b))
    .map(([group, members]) => ({
      key: group,
      mark: <DesktopIcon name="Tag" size={16} />,
      body: (
        <>
          <b>{group || (groups.size > 1 ? "Other tags" : "Tags")}</b>
          <p>
            {group
              ? "A ticket can have one of these"
              : "A ticket can have several"}
          </p>
        </>
      ),
      end: <Chips entries={members.map((tag) => [tag.name, tag.color])} />,
    }));
}
