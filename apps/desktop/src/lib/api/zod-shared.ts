/**
 * Zod counterparts of tiny shared wire schemas for lazy-only modules that
 * compose them inside `z.object(...)` / `z.array(...)`. Never imported at boot.
 */
import { z } from "zod";
import { lazySchema } from "@/lib/api/lazy-schema";
import { tagCollections, ticketTagColors } from "@/lib/api/ticket-tag-groups";

export const projectStatusRefZodSchema = lazySchema(() =>
  z.object({ id: z.string(), name: z.string(), color: z.string() }),
);

export const recordOriginZodSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    created_at: z.string(),
    actor: z.string().nullable(),
    device_label: z.string().nullable(),
    checkout_label: z.string().nullable(),
    channel: z.enum(["command_line", "desktop", "automation"]).nullable(),
    source_label: z.string().nullable(),
  }),
);

export const latestUpdateZodSchema = lazySchema(() =>
  z.object({
    activity_id: z.string(),
    brief: z.object({ text: z.string(), truncated: z.boolean() }),
    reported_at: z.string(),
    updated_at: z.string(),
    editing_agent: z.string().nullable(),
    origin: recordOriginZodSchema.nullish(),
    supporting_document_id: z.string().nullable(),
  }),
);

export const retentionZodSchema = z.enum(["active", "archived", "trashed"]);
export const colorZodSchema = z.enum(ticketTagColors);
export const tagCollectionZodSchema = z.enum(tagCollections);
