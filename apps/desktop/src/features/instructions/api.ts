import {
  documentSchema,
  documentSummarySchema,
  instructionModeSchema,
  instructionTopicSchema,
  type InstructionMode,
  type InstructionTopic,
} from "@/features/documents/api";
import type { LinkRef } from "@/features/chats/client";
import { invoke } from "@/lib/api/bridge-failure";
import { read, skip, useRead } from "@/lib/workspace-reads";
import { z } from "zod";
import { guideSourceSchema } from "./guide-source";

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

const projectGuideModeSchema = z.enum(["inherit", "guide", "none"]);
const projectInstructionsSchema = z.object({
  project_id: z.string(),
  project_name: z.string(),
  archived: z.boolean(),
  guide_mode: projectGuideModeSchema,
  guide_id: z.string().nullable(),
  trashed_guide: documentSummarySchema.nullable(),
  effective_guide: documentSummarySchema.nullable(),
  topics: z.array(
    z.object({
      topic: instructionTopicSchema,
      document: documentSummarySchema.nullable(),
      instruction_mode: instructionModeSchema.nullable(),
      trashed: z.boolean(),
      first_line: z.string(),
      workspace_has_instructions: z.boolean(),
      workspace_first_line: z.string().optional(),
    }),
  ),
});
export type ProjectInstructions = z.infer<typeof projectInstructionsSchema>;

const projectInstructionsSummarySchema = z.object({
  project_id: z.string(),
  project_name: z.string(),
  archived: z.boolean(),
  guide_mode: projectGuideModeSchema,
  guide_id: z.string().nullable(),
  guide_title: z.string().nullable(),
  has_trashed_guide: z.boolean(),
  topic_count: z.number(),
  trashed_topic_count: z.number(),
});

const projectInstructionsRead = read({
  key: "project-instructions",
  call: async (projectId: string) =>
    projectInstructionsSchema.parse(
      await invoke("project_instructions", { projectId }),
    ),
  failure: "load the Project’s instructions",
});

export function useProjectInstructions(projectId: string) {
  return useRead(projectInstructionsRead, projectId);
}

export type ProjectInstructionsSummary = z.infer<
  typeof projectInstructionsSummarySchema
>;

const projectInstructionsSummariesRead = read({
  key: "project-instructions-summaries",
  call: async (includeArchived: boolean) =>
    z
      .array(projectInstructionsSummarySchema)
      .parse(
        await invoke("project_instructions_summaries", { includeArchived }),
      ),
  failure: "load Project instruction summaries",
});

export function useProjectInstructionsSummaries(includeArchived = false) {
  return useRead(projectInstructionsSummariesRead, includeArchived);
}

const chatWorkflowGuidePreviewSchema = z.object({
  guide: z.object({ id: z.string(), title: z.string() }).nullable(),
  source: guideSourceSchema,
  workspace_guide_title: z.string().nullable(),
  project: z
    .object({
      id: z.string(),
      name: z.string(),
      matched_by: z.enum(["worktree", "folder", "linked_project"]),
    })
    .nullable(),
});

export type ChatWorkflowGuidePreview = z.infer<
  typeof chatWorkflowGuidePreviewSchema
>;

export type ChatWorkflowGuideScope = {
  folder: string | null;
  worktreeId: string | null;
  newWorktree: boolean;
  links: LinkRef[];
};

const chatWorkflowGuidePreviewRead = read({
  key: "chat-workflow-guide-preview",
  call: async (scope: ChatWorkflowGuideScope) =>
    chatWorkflowGuidePreviewSchema.parse(
      await invoke("preview_chat_workflow_guide", scope),
    ),
  failure: "preview the Chat’s Workflow guide",
});

export function useChatWorkflowGuidePreview(scope: ChatWorkflowGuideScope) {
  return useRead(chatWorkflowGuidePreviewRead, scope);
}

export type ProjectWorkflowGuideChoice =
  { mode: "inherit" } | { mode: "none" } | { mode: "guide"; guide_id: string };

const trashedWorkflowGuideSchema = z.object({
  was_active: z.boolean(),
  project_ids: z.array(z.string()),
});

export const instructions = {
  createTopic: async (topic: InstructionTopic, requestId: string) =>
    documentSchema.parse(
      await invoke("create_topic_instructions", { topic, requestId }),
    ),
  createProjectTopic: async (
    projectId: string,
    topic: InstructionTopic,
    requestId: string,
    initial?: { body?: string; mode?: InstructionMode },
  ) =>
    documentSchema.parse(
      await invoke("create_project_topic_instructions", {
        projectId,
        topic,
        requestId,
        ...initial,
      }),
    ),
  setProjectTopicMode: async (
    projectId: string,
    topic: InstructionTopic,
    documentId: string,
    mode: InstructionMode,
    requestId: string,
  ) =>
    documentSchema.parse(
      await invoke("set_project_topic_mode", {
        projectId,
        topic,
        documentId,
        mode,
        requestId,
      }),
    ),
  chooseProjectGuide: (
    projectId: string,
    choice: ProjectWorkflowGuideChoice,
    requestId: string,
  ) =>
    invoke<void>("choose_project_workflow_guide", {
      projectId,
      choice,
      requestId,
    }),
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
    trashedWorkflowGuideSchema.parse(
      await invoke("trash_workflow_guide", { id, requestId }),
    ),
  undoTrashGuide: (
    id: string,
    trash: z.infer<typeof trashedWorkflowGuideSchema>,
    requestId: string,
  ) =>
    invoke<void>("undo_trash_workflow_guide", {
      id,
      wasActive: trash.was_active,
      projectIds: trash.project_ids,
      requestId,
    }),
};
