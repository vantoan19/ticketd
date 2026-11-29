import {
  documentSchema,
  documentSummarySchema,
  instructionTopicSchema,
  type InstructionTopic,
} from "@/features/documents/api";
import { invoke } from "@/lib/api/bridge-failure";
import { read, skip, useRead } from "@/lib/workspace-reads";
import { z } from "zod";

const workspaceInstructionsSchema = z.object({
  active_guide_id: z.string().nullable(),
  guides: z.array(documentSummarySchema),
  trashed_guide: documentSummarySchema.nullable(),
  topics: z.array(
    z.object({
      topic: instructionTopicSchema,
      document: documentSummarySchema,
      trashed: z.boolean(),
      first_line: z.string(),
    }),
  ),
});
export type WorkspaceInstructions = z.infer<typeof workspaceInstructionsSchema>;

const workspaceInstructionsRead = read({
  key: "workspace-instructions",
  call: async () =>
    workspaceInstructionsSchema.parse(await invoke("workspace_instructions")),
  failure: "load the Workspace’s instructions",
});

export function useWorkspaceInstructions(enabled = true) {
  return useRead(workspaceInstructionsRead, enabled ? undefined : skip);
}

export const instructions = {
  createTopic: async (topic: InstructionTopic, requestId: string) =>
    documentSchema.parse(
      await invoke("create_topic_instructions", { topic, requestId }),
    ),
  createGuide: async (requestId: string) =>
    documentSchema.parse(await invoke("create_workflow_guide", { requestId })),
  chooseGuide: (id: string | null, requestId: string) =>
    invoke<void>("choose_workflow_guide", { id, requestId }),
  stopGuide: (id: string, requestId: string) =>
    invoke<void>("stop_workflow_guide", { id, requestId }),
  duplicateGuide: async (id: string, requestId: string) =>
    documentSchema.parse(
      await invoke("duplicate_workflow_guide", { id, requestId }),
    ),
  trashGuide: async (id: string, requestId: string) =>
    z.boolean().parse(await invoke("trash_workflow_guide", { id, requestId })),
  undoTrashGuide: (id: string, wasActive: boolean, requestId: string) =>
    invoke<void>("undo_trash_workflow_guide", { id, wasActive, requestId }),
};
