import { createContext, useContext } from "react";
import type { BackgroundTask } from "./client";

/** What the log tab and the Step badges read of their Chat. */
export type BackgroundTasks = {
  tasks: readonly BackgroundTask[];
  /** The Chat's harness, by its name ("Antigravity"). */
  harness: string;
  /** A sub-agent's name by its id; null for the Main Chat. */
  owner: (id: string) => string | null;
};

export const BackgroundTasksContext = createContext<BackgroundTasks>({
  tasks: [],
  harness: "",
  owner: () => null,
});

/** The task a Step started, by the Step's item id. */
export function useStepTask(toolId: string | undefined) {
  const { tasks } = useContext(BackgroundTasksContext);
  return toolId === undefined
    ? undefined
    : tasks.find((task) => task.tool_id === toolId);
}
