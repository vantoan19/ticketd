import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
} from "@/components/ui/select";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import { DockedViewBar } from "@/features/attachments/docked-view-bar";
import type { ArtifactVersionSummary } from "@/lib/api/artifacts";
import { useRead } from "@/lib/workspace-reads";
import { artifactRead } from "../artifact-reads";
import { fileIcon } from "../artifact-words";
import { ArtifactFilePreview } from "../ArtifactFilePreview";
import { tellApart } from "../history/history-words";
import { sameKind, type ComparisonSide } from "./compare-model";

export function ComparePane({
  artifactId,
  side,
  versions,
  onSide,
}: {
  artifactId: string;
  side: ComparisonSide;
  versions: ArtifactVersionSummary[];
  onSide: (side: ComparisonSide) => void;
}) {
  const read = useRead(artifactRead, {
    id: artifactId,
    version: side.version,
  });
  const [footer, setFooter] = useState<HTMLDivElement | null>(null);
  const label = (version: ArtifactVersionSummary) => {
    const apart = tellApart(version, versions);
    return `v${version.number}${apart ? ` · ${apart}` : ""}`;
  };
  const chosen = versions.find((version) => version.id === side.version);
  const version = chosen ? label(chosen) : "";
  const file = read.value?.files.find((each) => each.name === side.name);
  const filename = file?.filename ?? side.name;
  const names = sameKind(read.value?.files ?? [], filename).map(
    (each) => each.name,
  );
  if (names.length && !names.includes(side.name)) names.unshift(side.name);
  const named = `${filename}, ${version}`;
  return (
    <section className="artifact-compare-pane" aria-label={named}>
      <div className="artifact-compare-head">
        <DesktopIcon name={fileIcon(filename)} />
        {names.length > 1 ? (
          <span className="artifact-compare-file">
            <Select
              value={side.name}
              onValueChange={(name) => onSide({ ...side, name })}
            >
              <SelectTrigger
                variant="ghost"
                size="compact"
                aria-label={`File, ${named}`}
              >
                {filename}
              </SelectTrigger>
              <SelectContent>
                {names.map((name) => (
                  <SelectItem key={name} value={name}>
                    {name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </span>
        ) : (
          <span className="artifact-compare-name">{filename}</span>
        )}
        <span className="artifact-compare-version">
          <Select
            value={side.version}
            onValueChange={(next) => onSide({ ...side, version: next })}
          >
            <SelectTrigger
              variant="ghost"
              size="compact"
              aria-label={`File version, ${named}`}
            >
              {version}
            </SelectTrigger>
            <SelectContent align="end">
              {versions
                .filter((each) => !each.removed)
                .map((each) => (
                  <SelectItem key={each.id} value={each.id}>
                    {label(each)}
                  </SelectItem>
                ))}
            </SelectContent>
          </Select>
        </span>
      </div>
      <div className="artifact-compare-view">
        <DockedViewBar value={{ host: footer, label: named }}>
          {!read.value ? (
            read.failure ? (
              <FailureState failure={read.failure} onRetry={read.retry} />
            ) : (
              <PreviewLoading />
            )
          ) : !file ? (
            <div className="artifact-unavailable">
              <b>
                {version} has no {side.name}
              </b>
              Choose another version.
            </div>
          ) : file.missing !== null || !file.target ? (
            <div className="artifact-unavailable" role="alert">
              <DesktopIcon name={fileIcon(file.filename)} size={24} />
              <b>{file.filename} is unavailable</b>
              {file.missing}
              <Button
                variant="outline"
                size="compact"
                onClick={() => void read.retry()}
              >
                Retry
              </Button>
            </div>
          ) : (
            <ArtifactFilePreview key={file.target} file={file} focusable />
          )}
        </DockedViewBar>
      </div>
      <div className="artifact-compare-foot" ref={setFooter} />
    </section>
  );
}
