import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

export function droppedPlugin(paths: string[]): string | FailureDescription {
  const [path] = paths;
  if (paths.length === 1 && path) return path;
  return {
    ...describeFailure(null, "read plugins"),
    title: "Choose one plugin at a time.",
    sentence: "Drop a single plugin here or choose it from this computer.",
  };
}
