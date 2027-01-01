import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { PresentationContent as WirePresentation } from "./bindings/PresentationContent";
import type { SpreadsheetContent as WireSpreadsheet } from "./bindings/SpreadsheetContent";
import type { ValidatedWire } from "./validated-wire";

/** The exact member of the exact version a viewer draws. */
export type ArtifactMemberRef = {
  artifactId: string;
  versionId: string;
  member: string;
};

export const spreadsheetSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({
      kind: z.literal("workbook"),
      sheets: z.array(
        z.object({
          name: z.string(),
          rows: z.array(z.array(z.string())),
          truncated: z.boolean(),
          drawings: z.boolean(),
          id: z.number().int().nonnegative(),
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

const deckFillSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("solid"), color: z.string() }),
    z.object({
      kind: z.literal("gradient"),
      angle: z.number(),
      stops: z.array(z.object({ at: z.number(), color: z.string() })),
    }),
    z.object({ kind: z.literal("picture"), picture: z.number().int() }),
  ]),
);
export type DeckFill = z.infer<typeof deckFillSchema>;

const deckRunSchema = lazySchema(() =>
  z.object({
    text: z.string(),
    size: z.number(),
    bold: z.boolean(),
    italic: z.boolean(),
    underline: z.boolean(),
    spacing: z.number(),
    color: z.string(),
    font: z.string().nullable(),
  }),
);

const deckTextSchema = lazySchema(() =>
  z.object({
    anchor: z.enum(["top", "middle", "bottom"]),
    inset: z.tuple([z.number(), z.number(), z.number(), z.number()]),
    wrap: z.boolean(),
    paragraphs: z.array(
      z.object({
        align: z.enum(["left", "center", "right", "justify"]),
        line_spacing: z.number(),
        space_before: z.number(),
        margin_left: z.number(),
        indent: z.number(),
        bullet: z.string().nullable(),
        size: z.number(),
        runs: z.array(deckRunSchema),
      }),
    ),
  }),
);
export type DeckText = z.infer<typeof deckTextSchema>;

const deckShapeSchema = lazySchema(() =>
  z.object({
    x: z.number(),
    y: z.number(),
    width: z.number(),
    height: z.number(),
    rotation: z.number(),
    flip_h: z.boolean(),
    flip_v: z.boolean(),
    geometry: z.enum(["rect", "round_rect", "ellipse", "line"]),
    fill: deckFillSchema.nullable(),
    line: z.object({ color: z.string(), width: z.number() }).nullable(),
    picture: z
      .object({
        picture: z.number().int(),
        crop: z.object({
          left: z.number(),
          top: z.number(),
          right: z.number(),
          bottom: z.number(),
        }),
        description: z.string(),
      })
      .nullable(),
    text: deckTextSchema.nullable(),
  }),
);
export type DeckShape = z.infer<typeof deckShapeSchema>;

export const presentationSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({
      kind: z.literal("deck"),
      deck: z.object({
        width: z.number().positive(),
        height: z.number().positive(),
        slides: z
          .array(
            z.object({
              id: z.number().int(),
              background: deckFillSchema.nullable(),
              shapes: z.array(deckShapeSchema),
              missing: z.array(z.string()),
            }),
          )
          .min(1),
        pictures: z.array(z.string()),
      }),
    }),
    z.object({ kind: z.literal("unreadable"), reason: z.string() }),
  ]),
);
export type Presentation = ValidatedWire<
  typeof presentationSchema,
  WirePresentation
>;
export type Deck = Extract<Presentation, { kind: "deck" }>["deck"];
export type DeckSlide = Deck["slides"][number];

export const artifactViewerApi = {
  async presentation(ref: ArtifactMemberRef): Promise<Presentation> {
    return presentationSchema.parse(await invoke("artifact_presentation", ref));
  },
  async spreadsheet(ref: ArtifactMemberRef): Promise<Spreadsheet> {
    return spreadsheetSchema.parse(await invoke("artifact_spreadsheet", ref));
  },
};
