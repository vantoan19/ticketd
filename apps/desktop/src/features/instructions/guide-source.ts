import { z } from "zod";

const projectSource = {
  project_id: z.string(),
  project_name: z.string(),
};

export const guideSourceSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("workspace") }),
  z.object({ kind: z.literal("project"), ...projectSource }),
  z.object({ kind: z.literal("project_none"), ...projectSource }),
]);
