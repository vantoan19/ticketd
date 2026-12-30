import type { z } from "zod";
import type { GuardBase, Infer, Input } from "@/lib/wire-guard";

type SchemaInput<S> = S extends z.ZodType
  ? z.input<S>
  : S extends GuardBase<unknown, unknown>
    ? Input<S>
    : never;

type SchemaOutput<S> = S extends z.ZodType
  ? z.output<S>
  : S extends GuardBase<unknown, unknown>
    ? Infer<S>
    : never;

/** The existing parsed output, checked against the Rust producer's wire type. */
export type ValidatedWire<
  Schema extends z.ZodType | GuardBase<unknown, unknown>,
  Wire extends SchemaInput<Schema>,
> = SchemaOutput<Schema> & (Wire extends SchemaInput<Schema> ? unknown : never);
