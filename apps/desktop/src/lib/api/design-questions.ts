/** The questions Agents ask about a Design. */
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import { read } from "@/lib/workspace-reads";
import { fileRevisionSchema } from "./discussions";
import type { DesignQuestion as WireQuestion } from "./bindings/DesignQuestion";
import type { ValidatedWire } from "./validated-wire";

export const questionSchema = lazySchema(() =>
  z.object({
    discussion_id: z.string(),
    artifact_id: z.string(),
    title: z.string(),
    question: z.string(),
    answers: z.array(z.string()),
    asked_by: z.string(),
    asked_at: z.string(),
    open: z.boolean(),
    pinned: fileRevisionSchema.nullable(),
    chat_id: z.string().nullable(),
    agent_id: z.string().nullable(),
  }),
);

export type DesignQuestion = ValidatedWire<typeof questionSchema, WireQuestion>;

export const designQuestions = {
  list: async (artifactId: string) =>
    z
      .array(questionSchema)
      .parse(await invoke("design_questions", { artifactId })),
  open: async () =>
    z.array(questionSchema).parse(await invoke("design_questions_open")),
};

export const openQuestionsRead = read({
  key: "design-questions-open",
  call: () => designQuestions.open(),
  failure: "read the questions about your Designs",
});
