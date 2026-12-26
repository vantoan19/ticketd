import { useState, type Ref } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import type { ArtifactOlderGroup } from "@/lib/api/artifact-organize";
import { artifactTypes, type ArtifactType } from "@/lib/api/artifacts";
import { typeNames } from "../artifact-words";
import { ArtifactThumb } from "../ArtifactThumb";
import { moveRow, rowKey, versionLabel, type OlderDraft } from "./older-draft";

const ownerWords: Record<string, string> = {
  ticket: "ticket",
  plan: "Plan",
  document: "Document",
};

/** One group: which Files, in which order, and what the Artifact is called. */
export function GroupReview({
  group,
  draft,
  onChange,
  firstFile,
}: {
  group: ArtifactOlderGroup;
  draft: OlderDraft;
  onChange: (draft: OlderDraft) => void;
  /** Where the review starts. */
  firstFile: Ref<HTMLInputElement>;
}) {
  const [editing, setEditing] = useState(false);
  const owner = group.proposal.owner;
  const record = ownerWords[owner?.kind ?? ""] ?? "record";
  const intro = `These files came from the same ${record}. Check the order before grouping them.`;
  const kept = `Links still open the original files. Unselected files stay attached to the ${record}.`;
  return (
    <div className="artifact-older-list artifact-modal">
      <p className="artifact-older-note">{intro}</p>
      <div className="artifact-older-head">
        <ArtifactThumb
          type={draft.type}
          primary={group.proposal.primary}
          thumbnail={null}
        />
        {editing ? (
          <div className="artifact-older-fields">
            <Input
              aria-label="Artifact title"
              value={draft.title}
              onChange={(event) =>
                onChange({ ...draft, title: event.target.value })
              }
            />
            <select
              aria-label="Artifact type"
              value={draft.type}
              onChange={(event) =>
                onChange({
                  ...draft,
                  type: event.target.value as ArtifactType,
                })
              }
            >
              {artifactTypes.map((type) => (
                <option key={type} value={type}>
                  {typeNames[type]}
                </option>
              ))}
            </select>
          </div>
        ) : (
          <div>
            <b>{draft.title}</b>
            <span>{owner?.label}</span>
          </div>
        )}
        {!editing && (
          <IconButton
            type="button"
            label="Change title and type"
            size="icon-compact"
            onClick={() => setEditing(true)}
          >
            <DesktopIcon name="Pencil" />
          </IconButton>
        )}
      </div>
      {draft.rows.map((row, index) => (
        <div key={rowKey(row)} className="artifact-older-row">
          <label>
            <input
              ref={index === 0 ? firstFile : undefined}
              type="checkbox"
              checked={row.chosen}
              onChange={(event) =>
                onChange({
                  ...draft,
                  rows: draft.rows.map((each) =>
                    each === row
                      ? { ...each, chosen: event.target.checked }
                      : each,
                  ),
                })
              }
            />
            <span className="artifact-older-name">{row.step.filename}</span>
          </label>
          <span className="artifact-older-move">
            <IconButton
              type="button"
              label={`Move ${row.step.filename} earlier`}
              size="icon-card"
              disabled={index === 0}
              onClick={() => onChange(moveRow(draft, index, -1))}
            >
              <DesktopIcon name="ArrowUp" />
            </IconButton>
            <IconButton
              type="button"
              label={`Move ${row.step.filename} later`}
              size="icon-card"
              disabled={index === draft.rows.length - 1}
              onClick={() => onChange(moveRow(draft, index, 1))}
            >
              <DesktopIcon name="ArrowDown" />
            </IconButton>
          </span>
          <span className="artifact-older-version">
            {versionLabel(draft, row)}
          </span>
        </div>
      ))}
      <p className="artifact-older-note">{kept}</p>
    </div>
  );
}
