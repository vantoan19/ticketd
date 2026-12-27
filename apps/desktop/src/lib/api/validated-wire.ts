import type { z } from "zod";

/** The existing parsed output, checked against the Rust producer's wire type. */
export type ValidatedWire<
  Schema extends z.ZodType,
  Wire extends z.input<Schema>,
> = z.output<Schema> & (Wire extends z.input<Schema> ? unknown : never);
