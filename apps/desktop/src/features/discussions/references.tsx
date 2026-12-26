/** Records a person puts with a message, written after its words as plain links. */
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { IconButton } from "@/components/ui/icon-button";
import type { ArtifactViewLink } from "@/lib/api/bindings/ArtifactViewLink";
import { useKept } from "./kept";

export type Reference = Pick<ArtifactViewLink, "kind" | "record" | "label">;

const icons = {
  document: "FileText",
  ticket: "CircleDot",
  plan: "Layers",
} as const;

const LINE = /^Reference: \[([^\]]+)\]\(ticketd:\/\/[^)\s]+\)$/;

/** The words, then one line for each record. */
export const withReferences = (words: string, chosen: Reference[]) =>
  chosen.length
    ? `${words}\n\n${chosen
        .map(
          ({ kind, record, label }) =>
            `Reference: [${label.replace(/[[\]\n]/g, " ")}](ticketd://${kind}/${encodeURIComponent(record)})`,
        )
        .join("\n")}`
    : words;

/** The words as they were typed, and the names of the records that went with them. */
export function readReferences(body: string): {
  words: string;
  names: string[];
} {
  const lines = body.split("\n");
  const names: string[] = [];
  while (lines.length > 1) {
    const name = LINE.exec(lines.at(-1)!)?.[1];
    if (!name) break;
    names.unshift(name);
    lines.pop();
  }
  return names.length
    ? { words: lines.join("\n").trimEnd(), names }
    : { words: body, names };
}

/** What goes with the draft kept under `key`: its button, its rows and its dialog. */
export function useReferences(key: string, records: Reference[] | undefined) {
  const [chosen, setChosen] = useKept<Reference[]>(`refs:${key}`, []);
  const [choosing, setChoosing] = useState(false);
  const has = (one: Reference) =>
    chosen.some((each) => each.kind === one.kind && each.record === one.record);
  const left = records?.filter((record) => !has(record)) ?? [];
  return {
    chosen,
    clear: () => setChosen([]),
    button: records && (
      <Button
        type="button"
        variant="ghost-foreground"
        size="control"
        className="discussion-add-reference"
        aria-label="Add reference"
        onClick={() => setChoosing(true)}
      >
        <DesktopIcon name="Paperclip" size={14} />
        {chosen.length ? `${chosen.length} more` : "Add reference"}
      </Button>
    ),
    rows: chosen.map((record) => (
      <div
        key={`${record.kind} ${record.record}`}
        className="discussion-reference"
      >
        <DesktopIcon name="Paperclip" size={14} />
        <span className="truncate">{record.label}</span>
        <IconButton
          label={`Remove ${record.label}`}
          size="icon-control"
          onClick={() => setChosen(chosen.filter((each) => each !== record))}
        >
          <DesktopIcon name="X" />
        </IconButton>
      </div>
    )),
    dialog: choosing && (
      <DialogShell
        open
        variant="centered"
        size="sm"
        title="Add a reference"
        primaryLabel={null}
        blockedReason={null}
        onSubmit={() => {}}
        onOpenChange={(open) => !open && setChoosing(false)}
      >
        <div className="discussion-reference-list">
          {left.map((record) => (
            <Button
              key={`${record.kind} ${record.record}`}
              type="button"
              variant="ghost-foreground"
              onClick={() => {
                setChosen([...chosen, record]);
                setChoosing(false);
              }}
            >
              <DesktopIcon name={icons[record.kind]} />
              <span className="truncate">{record.label}</span>
            </Button>
          ))}
          {!left.length && (
            <p className="discussion-muted">
              {chosen.length
                ? "Everything linked to this Artifact is already added."
                : "Link a ticket, Plan or Document in Details to add it here."}
            </p>
          )}
        </div>
      </DialogShell>
    ),
  };
}
