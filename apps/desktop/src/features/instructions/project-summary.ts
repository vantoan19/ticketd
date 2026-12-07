import { plural } from "@/lib/format";
import type { ProjectInstructionsSummary } from "./api";

export function projectInstructionOverrides(
  summary: ProjectInstructionsSummary,
) {
  const guide = summary.has_trashed_guide
    ? "Guide in Trash"
    : summary.guide_mode === "none"
      ? "No workflow guide"
      : summary.guide_mode === "guide"
        ? summary.guide_title
          ? `Guide: ${summary.guide_title}`
          : "Custom guide"
        : "";
  return [
    guide,
    summary.topic_count > 0 &&
      `${plural(summary.topic_count, "topic")} customized`,
    summary.trashed_topic_count > 0 &&
      `${plural(summary.trashed_topic_count, "topic")} in Trash`,
  ]
    .filter(Boolean)
    .join(" · ");
}
