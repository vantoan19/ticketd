import { expect, test } from "vitest";
import type { UsageReading } from "@/features/chats/harness-store";
import { pickerUsageSummary } from "@/features/chats/picker-usage";

const NOW = Date.parse("2026-12-25T10:00:00Z");
const READ_AT = Math.floor((NOW - 30_000) / 1000);
const STALE_READ_AT = Math.floor((NOW - 5 * 60_000) / 1000);
const RESET_SOON = Math.floor((NOW + 2 * 3600_000) / 1000);

function reading(
  usedPercent: number,
  extra?: Partial<NonNullable<UsageReading["answer"]>>,
  readAt = READ_AT,
): UsageReading {
  const answer = {
    state: "reported" as const,
    identity: "id-1",
    account: null,
    plan: null,
    read_at: readAt,
    windows: [
      {
        label: "5h window",
        used_percent: usedPercent,
        resets_at: RESET_SOON,
        scope: "account" as const,
      },
    ],
    ...extra,
  };
  return { phase: "done", answer, observation: answer };
}

test("pickerUsageSummary formats healthy single window as % left with reset time", () => {
  const summary = pickerUsageSummary({
    reading: reading(42),
    now: NOW,
    online: true,
    model: "opus",
    supportsUsage: true,
  });
  expect(summary?.tone).toBe("healthy");
  expect(summary?.triggerBadge).toBeUndefined();
  expect(summary?.stripText).toContain("58% left");
  expect(summary?.stripText).toContain("5h window");
  expect(summary?.stripText).toContain("Resets");
});

test("pickerUsageSummary combines two distinct healthy pools for dual-pool harnesses", () => {
  const dual = reading(29, {
    windows: [
      {
        label: "Gemini",
        used_percent: 29,
        resets_at: RESET_SOON,
        scope: "account",
      },
      {
        label: "Claude & GPT",
        used_percent: 12,
        resets_at: RESET_SOON,
        scope: "account",
      },
    ],
  });
  const summary = pickerUsageSummary({
    reading: dual,
    now: NOW,
    online: true,
    model: "gemini-3-pro",
    supportsUsage: true,
  });
  expect(summary?.tone).toBe("healthy");
  expect(summary?.stripText).toBe(
    "Gemini · 71% left · Claude & GPT · 88% left",
  );
});

test("pickerUsageSummary flags warning >= 80% used and limit at 100% used", () => {
  const warn = pickerUsageSummary({
    reading: reading(84),
    now: NOW,
    online: true,
    model: "gpt-5.5-codex",
    supportsUsage: true,
  });
  expect(warn?.tone).toBe("warning");
  expect(warn?.triggerBadge).toBe("16%");
  expect(warn?.stripText).toContain("16% left");

  const limit = pickerUsageSummary({
    reading: reading(100),
    now: NOW,
    online: true,
    model: "gpt-5.5-codex",
    supportsUsage: true,
  });
  expect(limit?.tone).toBe("limit");
  expect(limit?.triggerBadge).toBe("Limit");
  expect(limit?.stripText).toContain("Limit reached");
});

test("pickerUsageSummary handles stale, offline, signed out, and unsupported usage", () => {
  const stale = pickerUsageSummary({
    reading: reading(84, undefined, STALE_READ_AT),
    now: NOW,
    online: true,
    supportsUsage: true,
  });
  expect(stale?.tone).toBe("warning");
  expect(stale?.stripText).toContain("Stale");

  const offline = pickerUsageSummary({
    reading: undefined,
    now: NOW,
    online: false,
    supportsUsage: true,
  });
  expect(offline).toEqual({
    tone: "warning",
    stripText: "Offline",
    srText: "Offline",
  });

  const signedOut = pickerUsageSummary({
    reading: {
      phase: "done",
      answer: {
        state: "signed_out",
        account: null,
        plan: null,
        read_at: null,
        windows: [],
      },
      observation: null,
    },
    now: NOW,
    online: true,
    supportsUsage: true,
  });
  expect(signedOut).toEqual({
    tone: "warning",
    stripText: "Signed out",
    srText: "Signed out",
  });

  expect(
    pickerUsageSummary({
      reading: reading(50),
      now: NOW,
      online: true,
      supportsUsage: false,
    }),
  ).toBeNull();
});

test("pickerUsageSummary does not leak another model's warning or limit onto the active model", () => {
  const otherModelLimit = reading(100, {
    windows: [
      {
        label: "Other model",
        used_percent: 100,
        resets_at: RESET_SOON,
        scope: { model: "other-model" },
      },
    ],
  });
  expect(
    pickerUsageSummary({
      reading: otherModelLimit,
      now: NOW,
      online: true,
      model: "active-model",
      supportsUsage: true,
    }),
  ).toBeNull();

  const withUnscopedFallback = reading(85, {
    windows: [
      {
        label: "Other model",
        used_percent: 100,
        resets_at: RESET_SOON,
        scope: { model: "other-model" },
      },
      {
        label: "Shared pool",
        used_percent: 85,
        resets_at: RESET_SOON,
        scope: { model: null },
      },
    ],
  });
  const fallback = pickerUsageSummary({
    reading: withUnscopedFallback,
    now: NOW,
    online: true,
    model: "active-model",
    supportsUsage: true,
  });
  expect(fallback?.tone).toBe("healthy");
  expect(fallback?.stripText).toContain("15% left");
  expect(fallback?.stripText).toContain("Shared pool");
  expect(fallback?.stripText).not.toContain("Other model");
  expect(fallback?.stripText).not.toContain("0% left");
  expect(fallback?.srText).not.toContain("Other model");
  expect(fallback?.triggerBadge).toBeUndefined();
});
