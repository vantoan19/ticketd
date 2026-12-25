import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { SpreadsheetContent as WireSpreadsheet } from "./bindings/SpreadsheetContent";
import type { ValidatedWire } from "./validated-wire";

/** The exact member of the exact version a viewer draws. */
export type ArtifactMemberRef = {
  artifactId: string;
  versionId: string;
  member: string;
};

const spreadsheetSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({
      kind: z.literal("workbook"),
      sheets: z.array(
        z.object({
          name: z.string(),
          rows: z.array(z.array(z.string())),
          truncated: z.boolean(),
          drawings: z.boolean(),
        }),
      ),
    }),
    z.object({ kind: z.literal("text"), text: z.string() }),
    z.object({ kind: z.literal("unreadable"), reason: z.string() }),
  ]),
);
export type Spreadsheet = ValidatedWire<
  typeof spreadsheetSchema,
  WireSpreadsheet
>;

export const artifactViewerApi = {
  async spreadsheet(ref: ArtifactMemberRef): Promise<Spreadsheet> {
    return spreadsheetSchema.parse(await invoke("artifact_spreadsheet", ref));
  },
};
