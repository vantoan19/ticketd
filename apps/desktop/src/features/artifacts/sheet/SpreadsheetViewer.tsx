import { useContext, useEffect, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { PreviewLoading } from "@/features/attachments/PreviewState";
import { useRead } from "@/lib/workspace-reads";
import { ArtifactFilePreview } from "../ArtifactFilePreview";
import { artifactSpreadsheetRead } from "../artifact-viewer-reads";
import { PreviewDiscussionContext } from "../preview-discussion";
import { useReportPlace } from "../use-report-place";
import { ViewerNotice } from "../ViewerNotice";
import type { MemberViewerProps } from "../viewer-place";
import "../viewer-notice.css";
import "./sheet.css";
import { SheetGrid } from "./SheetGrid";
import {
  enter,
  rangeName,
  sheetsOf,
  START,
  type SheetData,
  type Selection,
} from "./sheet-model";

/** A read-only workbook or table of one exact version. */
export function SpreadsheetViewer(props: MemberViewerProps) {
  const { artifactId, versionId, file, entry } = props;
  const read = useRead(artifactSpreadsheetRead, {
    artifactId,
    versionId,
    member: file.name,
  });
  const content = read.value;
  // Kept while the content is the same: the grid takes a new sheet as one just opened.
  const sheets = useMemo(
    () =>
      !content || content.kind === "unreadable"
        ? null
        : sheetsOf(content, file.filename),
    [content, file.filename],
  );
  if (!content)
    return read.failure ? (
      <FailureState failure={read.failure} onRetry={read.retry} />
    ) : (
      <PreviewLoading />
    );
  if (!sheets?.length)
    return (
      <>
        <ViewerNotice>
          {content.kind === "unreadable"
            ? content.reason
            : "This file can’t be shown as a table."}
        </ViewerNotice>
        <ArtifactFilePreview file={file} />
      </>
    );
  return <Sheets key={JSON.stringify(entry)} {...props} sheets={sheets} />;
}

function Sheets({
  file,
  entry,
  onPlace,
  sheets,
}: MemberViewerProps & { sheets: SheetData[] }) {
  const [state, setState] = useState(() => enter(sheets, entry));
  const [original, setOriginal] = useState(false);
  const { selection, notice } = state;
  const index = Math.min(state.sheet, sheets.length - 1);
  const sheet = sheets[index]!;
  const range = rangeName(selection);
  useReportPlace({ kind: "range", sheet: sheet.name, range }, onPlace);
  const discussion = useContext(PreviewDiscussionContext);
  const onFacts = discussion?.onFacts;
  const marks = discussion?.marks;
  useEffect(() => {
    if (!original)
      onFacts?.({
        member: file.name,
        picture: false,
        places: null,
        exact: "cells",
      });
  }, [onFacts, file.name, original]);
  const select = (next: Selection) =>
    setState({ sheet: index, selection: next, notice: null });
  const open = (next: number) =>
    setState({ sheet: next, selection: START, notice: null });

  if (original)
    return (
      <>
        <ViewerNotice
          action={
            <Button
              variant="ghost"
              size="compact"
              onClick={() => setOriginal(false)}
            >
              Back to sheet
            </Button>
          }
        >
          The original file
        </ViewerNotice>
        <ArtifactFilePreview file={file} />
      </>
    );
  const cut = [
    sheet.truncated && "Only part of this sheet is shown.",
    sheet.drawings && "Charts and pictures in this sheet aren’t shown.",
  ].filter(Boolean);
  return (
    <div className="sheet-viewer">
      <div className="sheet-bar">
        <b>{range}</b>
        <i className="sheet-bar-line" aria-hidden="true" />
        {sheets.length === 1 ? (
          <span className="sheet-name">{sheet.name}</span>
        ) : (
          <div className="sheet-tabs" role="tablist" aria-label="Sheets">
            {sheets.map((each, position) => (
              <Button
                key={each.name}
                role="tab"
                variant="ghost"
                size="compact"
                aria-selected={position === index}
                tabIndex={position === index ? 0 : -1}
                onClick={() => open(position)}
                onKeyDown={(event) => {
                  const step =
                    event.key === "ArrowRight"
                      ? 1
                      : event.key === "ArrowLeft"
                        ? -1
                        : 0;
                  if (!step) return;
                  event.preventDefault();
                  const next =
                    (position + step + sheets.length) % sheets.length;
                  open(next);
                  const tabs =
                    event.currentTarget.parentElement?.querySelectorAll<HTMLElement>(
                      "[role=tab]",
                    );
                  tabs?.[next]?.focus();
                }}
              >
                {each.name}
              </Button>
            ))}
          </div>
        )}
        {marks && (
          <span className="sheet-comment">
            <Button
              variant="ghost"
              size="compact"
              onClick={() =>
                marks.pick({
                  kind: "cells",
                  sheet_id: sheet.id ?? null,
                  sheet: sheet.name,
                  range,
                })
              }
            >
              <DesktopIcon name="MessageSquarePlus" />
              Comment on {range}
            </Button>
          </span>
        )}
      </div>
      {notice && <ViewerNotice>{notice}</ViewerNotice>}
      {cut.length > 0 && (
        <ViewerNotice
          action={
            <Button
              variant="ghost"
              size="compact"
              onClick={() => setOriginal(true)}
            >
              View file
            </Button>
          }
        >
          {cut.join(" ")}
        </ViewerNotice>
      )}
      <SheetGrid
        key={sheet.name}
        sheet={sheet}
        selection={selection}
        onSelect={select}
      />
    </div>
  );
}
