import { g, type Infer } from "@/lib/wire-guard";
import { lazySchema } from "./lazy-schema";
import { colorSchema } from "./ticket-tag-groups";

export const ticketTypeRefSchema = lazySchema(() =>
  g.object({
    id: g.string(),
    name: g.string(),
    icon: g.string(),
    color: colorSchema,
  }),
);

export type TicketTypeRef = Infer<typeof ticketTypeRefSchema>;
