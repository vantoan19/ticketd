import { Button } from "@/components/ui/button";
import { SettingsRow } from "@/features/settings/layout/SettingsList";
import { DownloadProgress } from "@/features/updates/DownloadProgress";
import {
  megabytes,
  named,
  type Program,
} from "@/features/settings/pages/agent-browser-program";

function Description({ program }: { program: Program }) {
  const { state } = program;
  switch (state.state) {
    case "ready":
      return `${named(program)} · Ready`;
    case "downloading":
      return (
        <DownloadProgress
          description={`Downloading ${named(program)} · ${megabytes(state.done)} of ${megabytes(state.total)} MB`}
          progress={Math.floor((state.done / state.total) * 100)}
        />
      );
    case "checking":
      return `Checking ${named(program)}…`;
    case "failed":
      return state.why;
    case "missing":
      return `${named(program)} is not downloaded`;
  }
}

export function AgentBrowserProgramRow({
  program,
  onRetry,
}: {
  program: Program;
  onRetry: () => void;
}) {
  const { state } = program.state;
  return (
    <SettingsRow
      title="Browser program"
      description={<Description program={program} />}
      trailing={
        (state === "failed" || state === "missing") && (
          <Button type="button" variant="outline" size="sm" onClick={onRetry}>
            Try again
          </Button>
        )
      }
    />
  );
}
