import { useId, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { ChatState } from "@/features/chats/client";
import type { HandoverAccess } from "@/features/chats/handover/access";
import { StatusIcon } from "@/features/tickets/StatusIcon";

const CHOICE = { allow: "Allow", ask: "Ask", block: "Block", mixed: "Mixed" };
const ACTION = {
  read: "Read",
  send: "Send",
  change: "Change",
  delete: "Delete",
};
const RECORD_ICON = {
  project: "Folder",
  ticket: "Ticket",
  plan: "Layers",
  document: "FileText",
} as const;

/** A record as the Chat knows it: a ticket keeps its status mark. */
export function recordIcon(
  kind: keyof typeof RECORD_ICON,
  id: string,
  links: ChatState["links"],
) {
  const link = links.find((each) => each.id === id);
  return link?.kind === "ticket" ? (
    <StatusIcon
      status={link.status}
      own={link.project_status}
      size={14}
      decorative
    />
  ) : (
    <DesktopIcon name={RECORD_ICON[kind]} size={14} />
  );
}

function Item({
  icon,
  name,
  detail,
}: {
  icon: ReactNode;
  name: string;
  detail?: string;
}) {
  return (
    <li>
      {icon}
      <span className="handover-reach-name">{name}</span>
      {detail && <small>{detail}</small>}
    </li>
  );
}

function choiceWords(
  choices: NonNullable<HandoverAccess["services"]>[number]["choices"],
) {
  const checks = (Object.keys(ACTION) as (keyof typeof ACTION)[]).flatMap(
    (kind) => {
      const choice = choices[kind];
      return choice ? [{ kind, choice }] : [];
    },
  );
  const first = checks[0]?.choice;
  if (
    first &&
    first !== "mixed" &&
    checks.every(({ choice }) => choice === first)
  )
    return CHOICE[first];
  return checks
    .map(({ kind, choice }) => `${ACTION[kind]}: ${CHOICE[choice]}`)
    .join(" · ");
}

/** Access metadata is distinct from the excerpts in the actual message. */
export function AccessDetails({
  access,
  heading,
  links = [],
  branch = "",
  changed = 0,
}: {
  access: HandoverAccess;
  heading: string;
  links?: ChatState["links"];
  branch?: string;
  changed?: number;
}) {
  const id = useId();
  const { folder, records, terminals, services, unknown } = access;
  const unchecked = [
    !folder && "folder",
    !records && "linked records",
    !terminals && "terminals",
    !services && "services",
  ].filter((part) => typeof part === "string");
  const uncheckedWords =
    unchecked.length > 1
      ? `${unchecked.slice(0, -1).join(", ")} or ${unchecked.at(-1)}`
      : unchecked[0];
  return (
    <section className="handover-part" aria-labelledby={id}>
      <h4 id={id}>{heading}</h4>
      <ul className="handover-reach">
        {folder && (
          <Item
            icon={<DesktopIcon name="Folder" size={14} />}
            name={
              folder.path.split(/[\\/]/).filter(Boolean).at(-1) ?? folder.path
            }
            detail={[
              folder.worktree?.branch ?? branch,
              !folder.available && "Unavailable",
              changed &&
                `${changed} ${changed === 1 ? "file" : "files"} changed`,
            ]
              .filter(Boolean)
              .join(" · ")}
          />
        )}
        {records?.map((record) => (
          <Item
            key={record.id}
            icon={recordIcon(record.kind, record.id, links)}
            name={record.reference ?? record.title}
          />
        ))}
        {terminals?.map((terminal) => (
          <Item
            key={terminal.id}
            icon={<DesktopIcon name="SquareTerminal" size={14} />}
            name={terminal.title || terminal.shell_name}
          />
        ))}
        {services?.map(({ connector, name, state, choices }) => (
          <Item
            key={connector}
            icon={<DesktopIcon name="Plug" size={14} />}
            name={name}
            detail={[
              state === "signed_out" && "Signed out",
              state === "unavailable" && "Unavailable",
              choiceWords(choices),
            ]
              .filter(Boolean)
              .join(" · ")}
          />
        ))}
      </ul>
      {uncheckedWords && <p>Couldn’t check {uncheckedWords}.</p>}
      {unknown.map(({ kind, sentence }) => (
        <p key={kind}>{sentence}</p>
      ))}
    </section>
  );
}
