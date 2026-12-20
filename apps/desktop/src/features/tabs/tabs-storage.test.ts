// @vitest-environment jsdom
import { afterEach, describe, expect, test } from "vitest";
import {
  DEFAULT_TABS_PANEL_WIDTH,
  DETAILS_COLUMN_WIDTH,
  MIN_MAIN_WIDTH,
  MIN_TABS_PANEL_WIDTH,
  TABS_OBJECT_STORAGE_PREFIX,
  TABS_PANEL_WIDTH_STORAGE_KEY,
  clampTabsPanelWidth,
  isDetailsDockedPopover,
  readMainObjectTabs,
  readTabsPanelWidth,
  remainingMainWidth,
  writeMainObjectTabs,
  writeTabsPanelWidth,
} from "@/features/tabs/tabs-storage";

afterEach(() => {
  localStorage.clear();
});

describe("tabs geometry & 480px Details boundary", () => {
  test("clamps panel width to [410, canvas - 480] when canvas is measured", () => {
    expect(DEFAULT_TABS_PANEL_WIDTH).toBe(520);
    expect(MIN_TABS_PANEL_WIDTH).toBe(410);
    expect(MIN_MAIN_WIDTH).toBe(480);
    expect(DETAILS_COLUMN_WIDTH).toBe(260);

    expect(clampTabsPanelWidth(520, 1260)).toBe(520);
    expect(clampTabsPanelWidth(300, 1260)).toBe(410);
    expect(clampTabsPanelWidth(900, 1260)).toBe(780); // 1260 - 480
    // Design v4: the untouched default is 480 once Details can't sit beside it;
    // a width the person chose is kept.
    expect(clampTabsPanelWidth(520, 1000)).toBe(480);
    expect(clampTabsPanelWidth(500, 1000)).toBe(500);
    // Very narrow canvas still respects 410 min panel width.
    expect(clampTabsPanelWidth(520, 820)).toBe(410);
    // Unmeasured canvas (0) preserves desired width >= 410.
    expect(clampTabsPanelWidth(600, 0)).toBe(600);
    expect(clampTabsPanelWidth(200, 0)).toBe(410);
  });

  test("Details stays inline >= 480px remaining and docks as popover below 480px", () => {
    // Panel open (520) + Details (260) at exact boundary 1260 => remaining 480 => inline column
    expect(remainingMainWidth(1260, true, 520)).toBe(480);
    expect(isDetailsDockedPopover(1260, true, 520)).toBe(false);

    // 1px narrower, the untouched default narrows to 480 (Design v4), so
    // Details still fits beside it until the canvas drops below 1220.
    expect(remainingMainWidth(1259, true, 520)).toBe(519);
    expect(isDetailsDockedPopover(1259, true, 520)).toBe(false);
    expect(remainingMainWidth(1219, true, 520)).toBe(479);
    expect(isDetailsDockedPopover(1219, true, 520)).toBe(true);

    // Widening panel by 1px on 1260 canvas crosses into popover mode
    expect(remainingMainWidth(1260, true, 521)).toBe(479);
    expect(isDetailsDockedPopover(1260, true, 521)).toBe(true);

    // When Tabs panel is closed, boundary is canvas - 260 >= 480 (740px)
    expect(remainingMainWidth(740, false, 520)).toBe(480);
    expect(isDetailsDockedPopover(740, false, 520)).toBe(false);
    expect(remainingMainWidth(739, false, 520)).toBe(479);
    expect(isDetailsDockedPopover(739, false, 520)).toBe(true);

    // Unmeasured canvas defaults to inline column
    expect(isDetailsDockedPopover(0, true, 520)).toBe(false);
  });
});

describe("device-only localStorage persistence", () => {
  test("reads default panel width without writing, writes/reads valid widths, recovers from corrupt JSON", () => {
    expect(readTabsPanelWidth()).toBe(520);
    expect(localStorage.length).toBe(0);

    writeTabsPanelWidth(612);
    expect(readTabsPanelWidth()).toBe(612);

    localStorage.setItem(TABS_PANEL_WIDTH_STORAGE_KEY, "not-a-number");
    expect(readTabsPanelWidth()).toBe(520);

    localStorage.setItem(TABS_PANEL_WIDTH_STORAGE_KEY, "-40");
    expect(readTabsPanelWidth()).toBe(520);

    // Very small persisted width clamps up to minimum 410
    localStorage.setItem(TABS_PANEL_WIDTH_STORAGE_KEY, "120");
    expect(readTabsPanelWidth()).toBe(410);
  });

  test("persists per-main-object state and clears key when closed & empty", () => {
    type Target = { id: string; title: string };
    const validate = (raw: unknown): Target | null =>
      raw &&
      typeof raw === "object" &&
      typeof (raw as Target).id === "string" &&
      typeof (raw as Target).title === "string"
        ? { id: (raw as Target).id, title: (raw as Target).title }
        : null;

    writeMainObjectTabs("chat:c1", {
      open: true,
      active: "t1",
      tabs: [
        { key: "t1", preview: true, target: { id: "t1", title: "App.tsx" } },
      ],
    });

    const restored = readMainObjectTabs("chat:c1", validate, (t) => t.id);
    expect(restored).toEqual({
      open: true,
      active: "t1",
      tabs: [
        { key: "t1", preview: true, target: { id: "t1", title: "App.tsx" } },
      ],
    });

    // Malformed payload recovers cleanly as null without throwing
    localStorage.setItem(
      `${TABS_OBJECT_STORAGE_PREFIX}chat:corrupt`,
      "{broken",
    );
    expect(
      readMainObjectTabs("chat:corrupt", validate, (t) => t.id),
    ).toBeNull();

    // Writing default closed & empty removes storage entry
    writeMainObjectTabs("chat:c1", { open: false, active: null, tabs: [] });
    expect(
      localStorage.getItem(`${TABS_OBJECT_STORAGE_PREFIX}chat:c1`),
    ).toBeNull();
  });
});
