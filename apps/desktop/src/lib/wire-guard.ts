/**
 * Zero-dependency strict wire validator for boot-path IPC/storage schemas.
 * Mirrors the Zod surface used at startup so `vendor-zod` stays out of the
 * initial boot bundle while preserving runtime checks and TypeScript types.
 */

export interface WireGuardIssue {
  path: string;
  message: string;
}

export class WireGuardError extends Error {
  readonly issues: readonly WireGuardIssue[];

  constructor(issues: readonly WireGuardIssue[]) {
    const first = issues[0];
    super(
      first
        ? first.path
          ? `${first.path}: ${first.message}`
          : first.message
        : "Invalid wire payload",
    );
    this.name = "WireGuardError";
    this.issues = issues;
  }
}

export type SafeParseResult<T> =
  { success: true; data: T } | { success: false; error: WireGuardError };

const FAIL = Symbol("wire-guard-fail");
type StepResult<T> = T | typeof FAIL;

/** Covariant structural base accepted by combinators (`object`, `union`, `tuple`). */
export interface GuardBase<out Out = unknown, out In = Out> {
  readonly _out?: Out;
  readonly _in?: In;
  readonly _step: (
    value: unknown,
    path: string,
    issues: WireGuardIssue[],
  ) => StepResult<Out>;
  parse(value: unknown): Out;
  safeParse(value: unknown): SafeParseResult<Out>;
}

export interface Guard<Out, In = Out> extends GuardBase<Out, In> {
  optional(): Guard<Out | undefined, In | undefined>;
  nullable(): Guard<Out | null, In | null>;
  nullish(): Guard<Out | null | undefined, In | null | undefined>;
  default(fallback: Out | (() => Out)): Guard<Out, In | undefined>;
  catch(fallback: Out | (() => Out)): Guard<Out, unknown>;
  transform<Next>(fn: (value: Out) => Next): Guard<Next, In>;
  refine(predicate: (value: Out) => boolean, message?: string): Guard<Out, In>;
}

export type Infer<G> = G extends GuardBase<infer Out, unknown> ? Out : never;
export type Input<G> = G extends GuardBase<unknown, infer In> ? In : never;

function fail(
  issues: WireGuardIssue[],
  path: string,
  message: string,
): typeof FAIL {
  issues.push({ path, message });
  return FAIL;
}

function joinPath(base: string, key: string | number): string {
  if (typeof key === "number") return base ? `${base}[${key}]` : `[${key}]`;
  return base ? `${base}.${key}` : key;
}

function makeGuard<Out, In = Out>(
  step: (
    value: unknown,
    path: string,
    issues: WireGuardIssue[],
  ) => StepResult<Out>,
): Guard<Out, In> {
  const guard: Guard<Out, In> = {
    _step: step,
    parse(value: unknown): Out {
      const issues: WireGuardIssue[] = [];
      const result = step(value, "", issues);
      if (result === FAIL) throw new WireGuardError(issues);
      return result;
    },
    safeParse(value: unknown): SafeParseResult<Out> {
      const issues: WireGuardIssue[] = [];
      const result = step(value, "", issues);
      if (result === FAIL) {
        return { success: false, error: new WireGuardError(issues) };
      }
      return { success: true, data: result };
    },
    optional() {
      return makeGuard<Out | undefined, In | undefined>(
        (value, path, issues) => {
          if (value === undefined) return undefined;
          return step(value, path, issues);
        },
      );
    },
    nullable() {
      return makeGuard<Out | null, In | null>((value, path, issues) => {
        if (value === null) return null;
        return step(value, path, issues);
      });
    },
    nullish() {
      return makeGuard<Out | null | undefined, In | null | undefined>(
        (value, path, issues) => {
          if (value === null || value === undefined) return value;
          return step(value, path, issues);
        },
      );
    },
    default(fallback) {
      return makeGuard<Out, In | undefined>((value, path, issues) => {
        if (value === undefined) {
          return typeof fallback === "function"
            ? (fallback as () => Out)()
            : fallback;
        }
        return step(value, path, issues);
      });
    },
    catch(fallback) {
      return makeGuard<Out, unknown>((value, path) => {
        const innerIssues: WireGuardIssue[] = [];
        const result = step(value, path, innerIssues);
        if (result !== FAIL) return result;
        return typeof fallback === "function"
          ? (fallback as () => Out)()
          : fallback;
      });
    },
    transform<Next>(fn: (value: Out) => Next) {
      return makeGuard<Next, In>((value, path, issues) => {
        const result = step(value, path, issues);
        if (result === FAIL) return FAIL;
        return fn(result);
      });
    },
    refine(predicate, message = "Invalid value") {
      return makeGuard<Out, In>((value, path, issues) => {
        const result = step(value, path, issues);
        if (result === FAIL) return FAIL;
        if (!predicate(result)) return fail(issues, path, message);
        return result;
      });
    },
  };
  return guard;
}

const UUID_RE =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const ISO_DATETIME_Z_RE =
  /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.\d+)?Z$/;
const ISO_DATETIME_OFFSET_RE =
  /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.\d+)?(?:Z|([+-])(\d{2}):(\d{2}))$/;

function daysInMonth(year: number, month: number): number {
  switch (month) {
    case 2:
      return (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0 ? 29 : 28;
    case 4:
    case 6:
    case 9:
    case 11:
      return 30;
    default:
      return 31;
  }
}

function isValidIsoDatetime(value: string, allowOffset: boolean): boolean {
  const match = (allowOffset ? ISO_DATETIME_OFFSET_RE : ISO_DATETIME_Z_RE).exec(
    value,
  );
  if (!match) return false;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  const hour = Number(match[4]);
  const minute = Number(match[5]);
  const second = Number(match[6]);
  if (month < 1 || month > 12) return false;
  if (day < 1 || day > daysInMonth(year, month)) return false;
  if (hour > 23 || minute > 59 || second > 59) return false;
  if (match[8] !== undefined && match[9] !== undefined) {
    const offsetHour = Number(match[8]);
    const offsetMinute = Number(match[9]);
    if (offsetHour > 23 || offsetMinute > 59) return false;
  }
  return !Number.isNaN(Date.parse(value));
}

export interface StringGuard extends Guard<string, string> {
  min(n: number): StringGuard;
  max(n: number): StringGuard;
  trim(): StringGuard;
  regex(pattern: RegExp): StringGuard;
  startsWith(prefix: string): StringGuard;
  uuid(): StringGuard;
  url(): StringGuard;
}

type StringStep =
  | { readonly kind: "trim" }
  | {
      readonly kind: "check";
      readonly run: (value: string) => string | null;
    };

function makeStringGuard(steps: readonly StringStep[]): StringGuard {
  const base = makeGuard<string, string>((value, path, issues) => {
    if (typeof value !== "string") {
      return fail(issues, path, "Expected string");
    }
    let current = value;
    for (const step of steps) {
      if (step.kind === "trim") {
        current = current.trim();
      } else {
        const error = step.run(current);
        if (error !== null) return fail(issues, path, error);
      }
    }
    return current;
  });
  const addCheck = (run: (value: string) => string | null) =>
    makeStringGuard([...steps, { kind: "check", run }]);
  return {
    ...base,
    min: (n) =>
      addCheck((v) => (v.length >= n ? null : `Expected length >= ${n}`)),
    max: (n) =>
      addCheck((v) => (v.length <= n ? null : `Expected length <= ${n}`)),
    trim: () => makeStringGuard([...steps, { kind: "trim" }]),
    regex: (pattern) =>
      addCheck((v) => (pattern.test(v) ? null : "Invalid format")),
    startsWith: (prefix) =>
      addCheck((v) =>
        v.startsWith(prefix) ? null : `Expected prefix "${prefix}"`,
      ),
    uuid: () => addCheck((v) => (UUID_RE.test(v) ? null : "Invalid UUID")),
    url: () =>
      addCheck((v) => {
        try {
          new URL(v);
          return null;
        } catch {
          return "Invalid URL";
        }
      }),
  };
}

export interface NumberGuard extends Guard<number, number> {
  int(): NumberGuard;
  min(n: number): NumberGuard;
  max(n: number): NumberGuard;
  nonnegative(): NumberGuard;
  positive(): NumberGuard;
  finite(): NumberGuard;
}

function makeNumberGuard(
  checks: readonly ((value: number) => string | null)[],
): NumberGuard {
  const base = makeGuard<number, number>((value, path, issues) => {
    if (typeof value !== "number" || !Number.isFinite(value)) {
      return fail(issues, path, "Expected number");
    }
    for (const check of checks) {
      const error = check(value);
      if (error !== null) return fail(issues, path, error);
    }
    return value;
  });
  return {
    ...base,
    int: () =>
      makeNumberGuard([
        ...checks,
        (v) => (Number.isInteger(v) ? null : "Expected integer"),
      ]),
    min: (n) =>
      makeNumberGuard([...checks, (v) => (v >= n ? null : `Expected >= ${n}`)]),
    max: (n) =>
      makeNumberGuard([...checks, (v) => (v <= n ? null : `Expected <= ${n}`)]),
    nonnegative: () =>
      makeNumberGuard([...checks, (v) => (v >= 0 ? null : "Expected >= 0")]),
    positive: () =>
      makeNumberGuard([...checks, (v) => (v > 0 ? null : "Expected > 0")]),
    finite: () =>
      makeNumberGuard([
        ...checks,
        (v) => (Number.isFinite(v) ? null : "Expected finite number"),
      ]),
  };
}

export interface ArrayGuard<
  Out,
  In = Out,
  Item extends GuardBase<unknown, unknown> = GuardBase<Out, In>,
> extends Guard<Out[], In[]> {
  readonly element: Item;
  min(n: number): ArrayGuard<Out, In, Item>;
  max(n: number): ArrayGuard<Out, In, Item>;
}

function makeArrayGuard<Out, In, Item extends GuardBase<unknown, unknown>>(
  item: Item,
  minLen?: number,
  maxLen?: number,
): ArrayGuard<Out, In, Item> {
  const base = makeGuard<Out[], In[]>((value, path, issues) => {
    if (!Array.isArray(value)) return fail(issues, path, "Expected array");
    if (minLen !== undefined && value.length < minLen) {
      return fail(issues, path, `Expected at least ${minLen} items`);
    }
    if (maxLen !== undefined && value.length > maxLen) {
      return fail(issues, path, `Expected at most ${maxLen} items`);
    }
    const out: Out[] = [];
    for (let i = 0; i < value.length; i += 1) {
      const parsed = item._step(value[i], joinPath(path, i), issues);
      if (parsed === FAIL) return FAIL;
      out.push(parsed as Out);
    }
    return out;
  });
  return {
    ...base,
    element: item,
    min: (n) => makeArrayGuard(item, n, maxLen),
    max: (n) => makeArrayGuard(item, minLen, n),
  };
}

type GuardShape = Record<string, GuardBase<unknown, unknown>>;

type OptionalOutputKeys<S extends GuardShape> = {
  [K in keyof S]: undefined extends Infer<S[K]> ? K : never;
}[keyof S];

type RequiredOutputKeys<S extends GuardShape> = Exclude<
  keyof S,
  OptionalOutputKeys<S>
>;

type ObjectOutput<S extends GuardShape> = {
  [K in RequiredOutputKeys<S>]: Infer<S[K]>;
} & {
  [K in OptionalOutputKeys<S>]?: Infer<S[K]>;
};

type OptionalInputKeys<S extends GuardShape> = {
  [K in keyof S]: undefined extends Input<S[K]> ? K : never;
}[keyof S];

type RequiredInputKeys<S extends GuardShape> = Exclude<
  keyof S,
  OptionalInputKeys<S>
>;

type ObjectInput<S extends GuardShape> = {
  [K in RequiredInputKeys<S>]: Input<S[K]>;
} & {
  [K in OptionalInputKeys<S>]?: Input<S[K]>;
};

type Simplify<T> = { [K in keyof T]: T[K] } & {};

export interface ObjectGuardBase<
  S extends GuardShape = GuardShape,
> extends GuardBase<Simplify<ObjectOutput<S>>, Simplify<ObjectInput<S>>> {
  readonly shape: S;
}

export interface ObjectGuard<S extends GuardShape> extends Guard<
  Simplify<ObjectOutput<S>>,
  Simplify<ObjectInput<S>>
> {
  readonly shape: S;
  extend<Extra extends GuardShape>(
    extra: Extra,
  ): ObjectGuard<Omit<S, keyof Extra> & Extra>;
  pick<Keys extends keyof S>(mask: { [K in Keys]: true }): ObjectGuard<
    Pick<S, Keys>
  >;
  omit<Keys extends keyof S>(mask: { [K in Keys]: true }): ObjectGuard<
    Omit<S, Keys>
  >;
  passthrough(): Guard<
    Simplify<ObjectOutput<S>> & Record<string, unknown>,
    Simplify<ObjectInput<S>> & Record<string, unknown>
  >;
}

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function makeObjectGuard<S extends GuardShape>(
  shape: S,
  keepUnknown = false,
): ObjectGuard<S> {
  const keys = Object.keys(shape);
  const base = makeGuard<Simplify<ObjectOutput<S>>, Simplify<ObjectInput<S>>>(
    (value, path, issues) => {
      if (!isPlainRecord(value)) {
        return fail(issues, path, "Expected object");
      }
      const out: Record<string, unknown> = keepUnknown ? { ...value } : {};
      for (const key of keys) {
        const fieldGuard = shape[key];
        if (!fieldGuard) continue;
        const hasKey = Object.prototype.hasOwnProperty.call(value, key);
        const parsed = fieldGuard._step(
          hasKey ? value[key] : undefined,
          joinPath(path, key),
          issues,
        );
        if (parsed === FAIL) return FAIL;
        if (parsed !== undefined || hasKey) {
          out[key] = parsed;
        }
      }
      return out as Simplify<ObjectOutput<S>>;
    },
  );
  return {
    ...base,
    shape,
    extend<Extra extends GuardShape>(extra: Extra) {
      return makeObjectGuard(
        { ...shape, ...extra } as Omit<S, keyof Extra> & Extra,
        keepUnknown,
      );
    },
    pick<Keys extends keyof S>(mask: { [K in Keys]: true }) {
      const next: Record<string, GuardBase<unknown, unknown>> = {};
      for (const key of Object.keys(mask)) {
        const guard = shape[key];
        if (guard) next[key] = guard;
      }
      return makeObjectGuard(next as Pick<S, Keys>, keepUnknown);
    },
    omit<Keys extends keyof S>(mask: { [K in Keys]: true }) {
      const next: Record<string, GuardBase<unknown, unknown>> = {};
      for (const key of keys) {
        if (!Object.prototype.hasOwnProperty.call(mask, key)) {
          const guard = shape[key];
          if (guard) next[key] = guard;
        }
      }
      return makeObjectGuard(next as Omit<S, Keys>, keepUnknown);
    },
    passthrough() {
      return makeObjectGuard(shape, true) as unknown as Guard<
        Simplify<ObjectOutput<S>> & Record<string, unknown>,
        Simplify<ObjectInput<S>> & Record<string, unknown>
      >;
    },
  };
}

type TupleOutputs<T extends readonly GuardBase<unknown, unknown>[]> = {
  [K in keyof T]: Infer<T[K]>;
};
type TupleInputs<T extends readonly GuardBase<unknown, unknown>[]> = {
  [K in keyof T]: Input<T[K]>;
};

export const g = {
  string: (): StringGuard => makeStringGuard([]),
  uuid: (): StringGuard => makeStringGuard([]).uuid(),
  url: (): StringGuard => makeStringGuard([]).url(),
  iso: {
    datetime(options?: { offset?: boolean }): StringGuard {
      const allowOffset = Boolean(options?.offset);
      return makeStringGuard([
        {
          kind: "check",
          run: (v) =>
            isValidIsoDatetime(v, allowOffset) ? null : "Invalid ISO datetime",
        },
      ]);
    },
  },
  number: (): NumberGuard => makeNumberGuard([]),
  boolean: (): Guard<boolean, boolean> =>
    makeGuard<boolean, boolean>((value, path, issues) =>
      typeof value === "boolean"
        ? value
        : fail(issues, path, "Expected boolean"),
    ),
  unknown: (): Guard<unknown, unknown> => makeGuard<unknown, unknown>((v) => v),
  literal<T extends string | number | boolean | null>(
    expected: T,
  ): Guard<T, T> {
    return makeGuard<T, T>((value, path, issues) =>
      value === expected
        ? expected
        : fail(issues, path, `Expected literal ${String(expected)}`),
    );
  },
  enum<const Values extends readonly [string, ...string[]]>(
    values: Values,
  ): Guard<Values[number], Values[number]> {
    const allowed = new Set<string>(values);
    return makeGuard<Values[number], Values[number]>((value, path, issues) =>
      typeof value === "string" && allowed.has(value)
        ? (value as Values[number])
        : fail(issues, path, `Expected one of ${values.join(", ")}`),
    );
  },
  array<Item extends GuardBase<unknown, unknown>>(
    item: Item,
  ): ArrayGuard<Infer<Item>, Input<Item>, Item> {
    return makeArrayGuard(
      item as unknown as GuardBase<Infer<Item>, Input<Item>> & Item,
    );
  },
  tuple<
    const Items extends readonly [
      GuardBase<unknown, unknown>,
      ...GuardBase<unknown, unknown>[],
    ],
  >(items: Items): Guard<TupleOutputs<Items>, TupleInputs<Items>> {
    return makeGuard<TupleOutputs<Items>, TupleInputs<Items>>(
      (value, path, issues) => {
        if (!Array.isArray(value) || value.length !== items.length) {
          return fail(issues, path, `Expected tuple of length ${items.length}`);
        }
        const out: unknown[] = [];
        for (let i = 0; i < items.length; i += 1) {
          const guard = items[i];
          if (!guard) return FAIL;
          const parsed = guard._step(value[i], joinPath(path, i), issues);
          if (parsed === FAIL) return FAIL;
          out.push(parsed);
        }
        return out as unknown as TupleOutputs<Items>;
      },
    );
  },
  record<K extends string, VOut, VIn>(
    keyGuard: GuardBase<K, K>,
    valueGuard: GuardBase<VOut, VIn>,
  ): Guard<Record<K, VOut>, Record<K, VIn>> {
    return makeGuard<Record<K, VOut>, Record<K, VIn>>((value, path, issues) => {
      if (!isPlainRecord(value)) {
        return fail(issues, path, "Expected record object");
      }
      const out = {} as Record<K, VOut>;
      for (const [key, entry] of Object.entries(value)) {
        const parsedKey = keyGuard._step(key, joinPath(path, key), issues);
        if (parsedKey === FAIL) return FAIL;
        const parsedVal = valueGuard._step(entry, joinPath(path, key), issues);
        if (parsedVal === FAIL) return FAIL;
        out[parsedKey] = parsedVal;
      }
      return out;
    });
  },
  object<S extends GuardShape>(shape: S): ObjectGuard<S> {
    return makeObjectGuard(shape);
  },
  union<
    const Options extends readonly [
      GuardBase<unknown, unknown>,
      ...GuardBase<unknown, unknown>[],
    ],
  >(options: Options): Guard<Infer<Options[number]>, Input<Options[number]>> {
    return makeGuard<Infer<Options[number]>, Input<Options[number]>>(
      (value, path, issues) => {
        for (const option of options) {
          const branchIssues: WireGuardIssue[] = [];
          const parsed = option._step(value, path, branchIssues);
          if (parsed !== FAIL) return parsed as Infer<Options[number]>;
        }
        return fail(issues, path, "Value did not match any union branch");
      },
    );
  },
  discriminatedUnion<
    Key extends string,
    const Options extends readonly [
      ObjectGuardBase<GuardShape>,
      ...ObjectGuardBase<GuardShape>[],
    ],
  >(
    key: Key,
    options: Options,
  ): Guard<Infer<Options[number]>, Input<Options[number]>> {
    return makeGuard<Infer<Options[number]>, Input<Options[number]>>(
      (value, path, issues) => {
        if (!isPlainRecord(value)) {
          return fail(issues, path, "Expected object");
        }
        const tag = value[key];
        for (const option of options) {
          const tagGuard = option.shape[key];
          if (!tagGuard) continue;
          const tagIssues: WireGuardIssue[] = [];
          if (tagGuard._step(tag, joinPath(path, key), tagIssues) !== FAIL) {
            return option._step(value, path, issues) as StepResult<
              Infer<Options[number]>
            >;
          }
        }
        return fail(
          issues,
          joinPath(path, key),
          `Invalid discriminator value: ${String(tag)}`,
        );
      },
    );
  },
  intersection<AOut, AIn, BOut, BIn>(
    left: GuardBase<AOut, AIn>,
    right: GuardBase<BOut, BIn>,
  ): Guard<AOut & BOut, AIn & BIn> {
    return makeGuard<AOut & BOut, AIn & BIn>((value, path, issues) => {
      const a = left._step(value, path, issues);
      if (a === FAIL) return FAIL;
      const b = right._step(value, path, issues);
      if (b === FAIL) return FAIL;
      if (isPlainRecord(a) && isPlainRecord(b)) {
        return { ...a, ...b } as AOut & BOut;
      }
      if (!Object.is(a, b)) {
        return fail(issues, path, "Intersection results could not be merged");
      }
      return a as AOut & BOut;
    });
  },
};

export type GuardLike<T> = {
  safeParse(value: unknown): { success: true; data: T } | { success: false };
};
