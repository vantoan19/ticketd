import { recordOriginSchema } from "@/lib/api/provenance";
import { invoke } from "@/lib/api/bridge-failure";
import { g, type Infer } from "@/lib/wire-guard";

export const latestUpdateSchema = g.object({
  activity_id: g.string(),
  brief: g.object({ text: g.string(), truncated: g.boolean() }),
  reported_at: g.string(),
  updated_at: g.string(),
  editing_agent: g.string().nullable(),
  origin: recordOriginSchema.nullish(),
  supporting_document_id: g.string().nullable(),
});
export type LatestUpdate = Infer<typeof latestUpdateSchema>;
export async function latestUpdate(
  reference: string,
): Promise<LatestUpdate | null> {
  return latestUpdateSchema
    .nullable()
    .parse(await invoke("latest_update", { reference }));
}

export async function latestReviewReport(
  reference: string,
  expectedStatusHistoryNumber?: number,
): Promise<LatestUpdate | null> {
  return latestUpdateSchema.nullable().parse(
    await invoke("latest_review_report", {
      reference,
      ...(expectedStatusHistoryNumber !== undefined && {
        expectedStatusHistoryNumber,
      }),
    }),
  );
}
