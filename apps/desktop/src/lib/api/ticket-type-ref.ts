import { g } from "@/lib/wire-guard";
import { lazySchema } from "./lazy-schema";
import { colorSchema } from "./ticket-tag-groups";
import type { TicketTypeRef as WireTicketTypeRef } from "./bindings/TicketTypeRef";
import type { ValidatedWire } from "./validated-wire";

export const ticketTypeRefSchema = lazySchema(() =>
  g.object({
    id: g.string(),
    name: g.string(),
    icon: g.string(),
    color: colorSchema,
  }),
);

export type TicketTypeRef = ValidatedWire<
  typeof ticketTypeRefSchema,
  WireTicketTypeRef
>;
