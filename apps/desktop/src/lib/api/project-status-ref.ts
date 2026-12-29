import { z } from "zod";
import { lazySchema } from "@/lib/api/lazy-schema";

/** A ticket's own status in its Project; absent for a built-in one. */
export const projectStatusRefSchema = lazySchema(() =>
  z.object({ id: z.string(), name: z.string(), color: z.string() }),
);
