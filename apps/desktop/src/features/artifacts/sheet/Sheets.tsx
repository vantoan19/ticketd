import { useEffect, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { PreviewDiscussion } from "../preview-discussion";
import { useReportPlace } from "../use-report-place";
import { ViewerNotice } from "../ViewerNotice";
import type { ViewerPlace } from "../viewer-place";
import "../viewer-notice.css";
import "./sheet.css";
import { SheetGrid } from "./SheetGrid";
import {
  enter,
  rangeName,
  START,
  type SheetData,
  type Selection,
} from "./sheet-model";

export function Sheets({
  name,
  discussion,
  renderOriginal,
  entry,
  onPlace,
  onComment,
  sheets,
}: {
  name: string;
  discussion?: PreviewDiscussion | null | undefined;
  renderOriginal?: (() => ReactNode) | undefined;
  entry?: ViewerPlace | undefined;
  onPlace?: ((place: ViewerPlace) => void) | undefined;
  onComment?: ((sheet: string, range: string) => void) | undefined;
  sheets: SheetData[];
}) {
  const [state, setState] = useState(() => enter(sheets, entry));
  const [original, setOriginal] = useState(false);
  const { selection, notice } = state;
  const index = Math.min(state.sheet, sheets.length - 1);
  const sheet = sheets[index]!;
  const range = rangeName(selection);
  useReportPlace({ kind: "range", sheet: sheet.name, range }, onPlace);
  const onFacts = discussion?.onFacts;
  const marks = discussion?.marks;
  useEffect(() => {
    if (!original)
      onFacts?.({
        member: name,
        picture: false,
        places: null,
        exact: "cells",
      });
  }, [onFacts, name, original]);
  const select = (next: Selection) =>
    setState({ sheet: index, selection: next, notice: null });
  const open = (next: number) =>
    setState({ sheet: next, selection: START, notice: null });

  if (original)
    return (
      <>
        <ViewerNotice
          action={
            renderOriginal && (
              <Button
                variant="ghost"
                size="compact"
                onClick={() => setOriginal(false)}
              >
                Back to sheet
              </Button>
            )
          }
        >
          The original file
        </ViewerNotice>
        {renderOriginal?.()}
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
        {(marks || onComment) && (
          <span className="sheet-comment">
            <Button
              variant="ghost"
              size="compact"
              onClick={() => {
                if (onComment) onComment(sheet.name, range);
                else
                  marks?.pick({
                    kind: "cells",
                    sheet_id: sheet.id ?? null,
                    sheet: sheet.name,
                    range,
                  });
              }}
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
            renderOriginal && (
              <Button
                variant="ghost"
                size="compact"
                onClick={() => setOriginal(true)}
              >
                View file
              </Button>
            )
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
