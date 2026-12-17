import type { ReactNode } from "react";
import { LoaderCircle } from "lucide-react";
import { Progress } from "@/components/ui/progress";

/**
 * Shared update download status readout: plain description when idle, an
 * indeterminate spinner when total bytes are unknown (`progress === null`), or
 * a labelled progress bar with percentage when determinate.
 */
export function DownloadProgress({
  description,
  progress,
}: {
  description: ReactNode;
  progress: number | null | undefined;
}) {
  if (progress === undefined) {
    return <span className="block">{description}</span>;
  }
  if (progress === null) {
    return (
      <span className="flex items-center gap-2">
        <LoaderCircle
          className="size-3.5 shrink-0 animate-spin"
          aria-hidden="true"
        />
        <span>{description}</span>
      </span>
    );
  }
  return (
    <span className="flex flex-col gap-1.5">
      <span>{description}</span>
      <span className="flex items-center gap-2">
        <Progress aria-label="Download progress" value={progress} />
        <span className="tabular-nums">{progress}%</span>
      </span>
    </span>
  );
}
