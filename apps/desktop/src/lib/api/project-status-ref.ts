import { g } from "@/lib/wire-guard";

/** A ticket's own status in its Project; absent for a built-in one. */
export const projectStatusRefSchema = g.object({
  id: g.string(),
  name: g.string(),
  color: g.string(),
});
