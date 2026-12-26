import { DesktopIcon } from "@/components/ui/desktop-icon";
import { fileIcon } from "../artifact-words";
import type { ArtifactOlderGroup } from "@/lib/api/artifact-organize";
import {
  chosenRows,
  currentFiles,
  rowKey,
  versionLabel,
  type OlderDraft,
} from "./older-draft";

/** What confirming would make, before anything is written. */
export function GroupPreview({
  group,
  draft,
}: {
  group: ArtifactOlderGroup;
  draft: OlderDraft;
}) {
  const rows = chosenRows(draft);
  const current = currentFiles(group, draft);
  return (
    <div className="artifact-older-list artifact-modal">
      <b>Grouping preview · {rows.length} files</b>
      <p>
        {draft.title} would have {rows.length} versions. Existing links keep
        opening the original Files.
        {current.length > 1 &&
          ` Current would hold ${current.join(", ").replace(/, ([^,]*)$/, " and $1")}.`}
      </p>
      {rows.map((row) => (
        <div key={rowKey(row)} className="artifact-older-row">
          <DesktopIcon name={fileIcon(row.step.filename)} />
          <span className="artifact-older-name">{row.step.filename}</span>
          <span className="artifact-older-version">
            {versionLabel(draft, row)}
          </span>
        </div>
      ))}
    </div>
  );
}
