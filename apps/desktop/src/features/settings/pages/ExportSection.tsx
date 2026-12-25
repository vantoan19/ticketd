import { useRef, useState, type ReactNode } from "react";
import { Check } from "@/features/settings/icons";
import { client } from "@/lib/api/client";
import { workspaceClient } from "@/lib/api/workspace";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { Button } from "@/components/ui/button";
import { CommandBlock } from "@/components/ui/command-block";
import { PathText } from "@/components/ui/path-text";
import { RevealButton } from "@/components/ui/reveal-button";
import { localDate } from "@/features/settings/settings-format";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import "@/features/settings/pages/export-page.css";
import "./export-failure.css";

/** The JSON row, then `children` (the rows under it), then the result of the last export as the list's footer. */
function JsonRows({ children }: { children: ReactNode }) {
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<{
    description: FailureDescription;
    retry: () => void;
  } | null>(null);
  const [savedPath, setSavedPath] = useState("");
  const exporting = useRef(false);
  const lastPath = useRef("");
  async function exportWorkspace(destination?: string) {
    // One save sheet at a time; Exporting… only once a path returns.
    if (exporting.current) return;
    exporting.current = true;
    try {
      const path =
        destination ??
        (await workspaceClient.chooseSavePath({
          title: "Export ticketd workspace",
          defaultPath: lastPath.current || `ticketd-export-${localDate()}.json`,
          filterName: "JSON",
          extension: "json",
        }));
      if (path === null) return;
      lastPath.current = path;
      setFailure(null);
      setSavedPath("");
      setBusy(true);
      try {
        await client.exportWorkspace(path);
        setSavedPath(path);
      } catch (reason) {
        setFailure({
          description: describeFailure(reason, "save the export"),
          retry: () => void exportWorkspace(path),
        });
      }
    } catch (reason) {
      setFailure({
        description: describeFailure(reason, "open the save dialog"),
        retry: () => void exportWorkspace(),
      });
    } finally {
      exporting.current = false;
      setBusy(false);
    }
  }
  function reportRevealFailure(description: FailureDescription | null) {
    if (!description) {
      setFailure(null);
      return;
    }
    setFailure({
      description,
      retry: () =>
        void workspaceClient.reveal(savedPath).then(
          () => setFailure(null),
          (reason: unknown) =>
            reportRevealFailure(describeFailure(reason, "show the export")),
        ),
    });
  }
  return (
    <>
      <SettingsRow
        title="Workspace as JSON"
        description="Every ticket, Document and Plan, Trash included, in one file."
        trailing={
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => void exportWorkspace()}
          >
            {busy ? "Exporting…" : "Export…"}
          </Button>
        }
      />
      {children}
      {(savedPath || failure) && (
        <SettingsListFooter
          actions={
            savedPath && (
              <RevealButton path={savedPath} onFailure={reportRevealFailure} />
            )
          }
        >
          {savedPath && (
            <span role="status" className="export-saved">
              <span className="export-saved-title">
                <Check size={14} aria-hidden="true" />
                Export saved
                <span className="sr-only"> to {savedPath}</span>
              </span>
              <PathText path={savedPath} />
            </span>
          )}
          {failure && (
            <div className="export-failure">
              <FailureAlert
                size="compact"
                failure={failure.description}
                onRetry={failure.retry}
              />
            </div>
          )}
        </SettingsListFooter>
      )}
    </>
  );
}

function MarkdownRow() {
  return (
    <SettingsRow
      variant="stacked"
      title="A ticket or Document as Markdown"
      description="With its files, from the command line."
    >
      <CommandBlock
        command="ticketd export-markdown --ticket TICKET --output FOLDER"
        copyLabel="Copy the Markdown export command"
      />
    </SettingsRow>
  );
}

/**
 * Backups & export › Export: copies to take the work elsewhere. Not restore
 * points: an export can't be restored.
 */
export function ExportSection() {
  return (
    <SettingsSection
      title="Export"
      caption="Copies to take your work elsewhere, as readable files. An export can't be restored."
    >
      <SettingsList>
        <JsonRows>
          <MarkdownRow />
        </JsonRows>
      </SettingsList>
    </SettingsSection>
  );
}
