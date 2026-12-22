import { z } from "zod";
import type { AgentChanges } from "@/features/agents/client";

/** What a draft may fill in. "Runs with" and the handle stay with the person. */
const draftSchema = z.object({
  name: z.string().trim().min(1),
  avatar: z.string().optional(),
  description: z.string().optional(),
  instructions: z.string().optional(),
  preferences: z.string().optional(),
});

/** A fence opens and closes on its own line; one inside a JSON string does not. */
const BLOCK = /^```ticketd-agent[ \t]*\n([\s\S]*?)\n```[ \t]*$/gm;

/**
 * The profile a reply proposes, or null. It is only ever a draft for the person
 * to review: reading it saves nothing.
 */
export function proposedProfile(reply: string): AgentChanges | null {
  const block = [...reply.matchAll(BLOCK)].at(-1)?.[1];
  if (block === undefined) return null;
  let value: unknown;
  try {
    value = JSON.parse(block);
  } catch {
    return null;
  }
  const draft = draftSchema.safeParse(value);
  return draft.success ? (draft.data as AgentChanges) : null;
}

/** The first message of a Chat that drafts a new Agent from a job description. */
export function describeJobRequest(job: string): string {
  return `Draft a ticketd Agent for this job:

${job.trim()}

Reply with a short note and one fenced block, exactly like this:

\`\`\`ticketd-agent
{"name": "…", "avatar": "one emoji", "description": "one line", "instructions": "Markdown", "preferences": "Markdown, only if I stated any"}
\`\`\`

Write instructions about how to do the job. Leave out lists of skills, tools or files: the Agent finds those when it works. Ask me if the job is unclear. When I ask for changes, send the whole block again.

Do not create or change an Agent yourself. I review the draft and save it.`;
}
