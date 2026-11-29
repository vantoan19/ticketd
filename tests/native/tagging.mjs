import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";

const {
  TICKETD_SMOKE_CLI: cli,
  TICKETD_SMOKE_DESKTOP: application,
  TICKETD_TEST_WORKSPACE: workspace,
  TICKETD_SMOKE_WEBVIEW_PROFILE: userDataFolder,
} = process.env;
const seedOnly = process.argv[2] === "--seed-only";
assert(process.argv.length === (seedOnly ? 3 : 2), "Expected only --seed-only");
assert(cli && path.isAbsolute(cli), "Set TICKETD_SMOKE_CLI to the built CLI");
assert(
  seedOnly || (application && path.isAbsolute(application)),
  "Set TICKETD_SMOKE_DESKTOP to the built debug desktop",
);
assert(
  workspace && path.isAbsolute(workspace) && !existsSync(workspace),
  "Set TICKETD_TEST_WORKSPACE to a new absolute database path",
);

const run = (...args) =>
  JSON.parse(execFileSync(cli, args, { encoding: "utf8", timeout: 15000 }));
const stage = "QA stage";
const original = "draft";
const replacement = "reviewed";
const ordinary = ["checklist", "keyboard", "reference", "synthetic"];
const documentTitle = "Tag QA runbook";
const untaggedTitle = "Tag QA checklist";
const unusedImage = "tag-qa-unused.png";
const linkedImage = "tag-qa-diagram.png";
const ticketTitle = "Tag QA native workflow";
const draftTags = [...ordinary, original].sort();
const revisedTags = [...ordinary, replacement].sort();

function seed() {
  const location = run("workspace");
  assert.equal(location.path, workspace, "CLI chose a different Workspace");
  assert.equal(location.format_version, null, "Expected a fresh Workspace");

  const folder = path.join(path.dirname(workspace), "tagging-fixtures");
  mkdirSync(folder);
  const documentBody = path.join(folder, "runbook.md");
  writeFileSync(documentBody, "Synthetic content for native tagging checks.\n");
  const image = path.join(folder, linkedImage);
  // A synthetic 96 × 64 PNG with two color fields.
  writeFileSync(
    image,
    "iVBORw0KGgoAAAANSUhEUgAAAGAAAABACAIAAABqVuVZAAAAd0lEQVR42u3Q0RAAMAwFsGoUakZjmkRtRlGN95G7EKT6TpT/TpQSJEiQIEGCBAkSJEiQIEGCBAkSJEiQIEGCBAkSJEiQIEGCBAkSJEiQIEGCBAkSJEiQIEGCBAkSJEiQIEGCBAkSJEiQIEGCBAkSJEiQIEGC8oIWdg/eO5J/3nwAAAAASUVORK5CYII=",
    "base64",
  );
  const project = run("project", "create", "Tag QA", folder, "--no-remote");
  const plan = run("plan", "create", "Tag QA plan");
  const ticket = run("create", ticketTitle, "--project", project.id);
  const reuseTicket = run(
    "create",
    "Tag QA reused file",
    "--project",
    project.id,
  );
  run("plan", "add", plan.id, ticket.reference);
  run("plan", "add", plan.id, reuseTicket.reference);
  const doc = run(
    "document",
    "create",
    "--title",
    documentTitle,
    "--body-file",
    documentBody,
  );
  const untagged = run(
    "document",
    "create",
    "--title",
    untaggedTitle,
    "--body-file",
    documentBody,
  );
  for (const item of [doc, untagged])
    run("document", "link-ticket", item.id, ticket.reference);
  for (const name of draftTags) run("document", "tag", doc.id, name);
  const diagram = run(
    "attachment",
    "add",
    "--local",
    "--ticket",
    ticket.reference,
    image,
  );
  // Four text files and one picture exercise the minimum stack size as well
  // as filtering the members of a stack.
  const textFiles = [1, 2, 3, 4].map((index) => {
    const notes = path.join(folder, `tag-qa-notes-${index}.txt`);
    writeFileSync(
      notes,
      `Synthetic notes for the native run, part ${index}.\n`,
    );
    return run(
      "attachment",
      "add",
      "--local",
      "--ticket",
      ticket.reference,
      notes,
    ).id;
  });
  run("attachment", "link", diagram.id, reuseTicket.reference);
  const unusedPath = path.join(folder, unusedImage);
  copyFileSync(image, unusedPath);
  const unused = run("attachment", "add", "--local", unusedPath);
  assert.notEqual(
    unused.id,
    diagram.id,
    "Expected an independent file identity",
  );
  assert.deepEqual(run("document", "tags", doc.id).sort(), draftTags);
  assert.deepEqual(run("document", "tags", untagged.id), []);
  assert.deepEqual(run("attachment", "tags", unused.id), []);
  assert.equal(run("attachment", "usage", diagram.id).protections.length, 2);
  return {
    document: doc.id,
    untaggedDocument: untagged.id,
    unusedImage: unused.id,
    linkedImage: diagram.id,
    linkedText: textFiles,
    ticket: ticket.reference,
    reuseTicket: reuseTicket.reference,
  };
}

const fixture = seed();
console.log(JSON.stringify({ fixture }));
if (seedOnly) process.exit(0);

const { remote } = await import("webdriverio");
const controls = 'nav[aria-label="Workspace controls"]';
const documentNavigator = ".documents-list-view";
const fileNavigator = 'section[aria-label="Files"]';
// The opening state is a separate article with an accessible label.
const reader = "article.document-workspace";
const details = 'aside[aria-label="Details"] section[aria-label="Tags"]';
const documentTagTrigger = `${reader} .document-tag-controls button[aria-haspopup="dialog"]`;
const fileTagTrigger = `${details} button[aria-haspopup="dialog"]`;
const groupForm = "input#ticket-tag-group-name";
const picker = '[role="dialog"][aria-label="Edit tags"]';
const tagSearch = `${picker} input[role="combobox"]`;
const overflow = '[role="dialog"][aria-label="More tags"]';
const tagOverflowButton = 'button[aria-label^="Show "][aria-label$=" tags"]';
const filterDialog = '[role="dialog"][aria-label="Filters"]';
const filterButton = (label) =>
  `//*[@role="dialog" and @aria-label="Filters"]//button[normalize-space(.)="${label}"]`;
const timeout = 15000;

const named = (role, label, dialog) =>
  `${dialog ? `//*[@role="dialog" and @aria-label="${dialog}"]` : ""}//*[@role="${role}" and normalize-space(.)="${label}"]`;
const settingsPage = (id) =>
  `nav[aria-label="Settings sections"] button[data-responsive-navigation="settings-section:${id}"]`;

// Scope browse checks to library rows. Previews and ticket stacks can repeat names.
const documentRow = (id = fixture.document) =>
  `button[data-document-row="${id}"]`;
const fileRowButton = (name) =>
  `button[data-attachment-id][aria-label="${name}"]`;
const fileRow = (name = unusedImage) =>
  `${fileNavigator} ${fileRowButton(name)}`;
const fileTag = (name) =>
  `//aside[@aria-label="Details"]//section[@aria-label="Tags"]//*[@data-tag-size="property" and normalize-space(.)="${name}"]`;

async function visible(browser, selector, shown = true) {
  if (!shown) {
    await browser.waitUntil(
      async () => {
        try {
          return !(await (await browser.$(selector)).isDisplayed());
        } catch (error) {
          // WebKit can find a closing overlay just as it loses its node handle.
          if (error.name === "stale element reference") return false;
          throw error;
        }
      },
      { timeout, timeoutMsg: `Expected ${selector} to stop being displayed` },
    );
    return;
  }
  const element = await browser.$(selector);
  await element.waitForDisplayed({ timeout });
  return element;
}

async function click(browser, selector) {
  const element = await visible(browser, selector);
  await browser.waitUntil(
    async () => (await element.isStable()) && (await element.isClickable()),
    { timeout, timeoutMsg: `Could not click ${selector}` },
  );
  await element.click();
}

async function waitForFocus(browser, element, timeoutMsg) {
  await browser.waitUntil(() => element.isFocused(), { timeout, timeoutMsg });
}

async function openTagPicker(browser, trigger, label) {
  const button = await visible(browser, trigger);
  await browser.waitUntil(async () => (await button.getText()) === label, {
    timeout,
    timeoutMsg: `The tag picker trigger should say ${label}`,
  });
  await click(browser, trigger);
  const input = await visible(browser, tagSearch);
  await waitForFocus(browser, input, "The tag picker should focus its search");
  return input;
}

async function expectTags(browser, collection, id, names) {
  await browser.waitUntil(
    () => {
      const stored = run(collection, "tags", id).sort();
      return JSON.stringify(stored) === JSON.stringify([...names].sort());
    },
    {
      timeout,
      timeoutMsg: `CLI did not report ${collection} tags ${names.join(", ")}`,
    },
  );
  console.log(
    `${collection} tags: ${JSON.stringify(run(collection, "tags", id))}`,
  );
}

async function expectGroupChangeNotice(browser, name) {
  const message = name ? `Set ${stage} to ${name}` : `Cleared ${stage}`;
  // Observe the confirmation promptly, then verify persistence separately with the CLI.
  await visible(
    browser,
    `//*[@data-slot="status-line" and @role="status"][.//span[normalize-space(.)="${message}"]]//button[normalize-space(.)="Undo"]`,
  );
}

async function withDesktop(scenario) {
  const browser = await remote({
    hostname: "127.0.0.1",
    port: 4444,
    logLevel: "error",
    // A failed session can leave an app process and its WebView2 profile open.
    connectionRetryCount: 0,
    capabilities: {
      "tauri:options": {
        application,
        ...(userDataFolder && { webviewOptions: { userDataFolder } }),
      },
    },
  });
  try {
    await browser.waitUntil(
      () => browser.execute(() => innerWidth > 0 && innerHeight > 0),
      { timeout, timeoutMsg: "The native viewport never opened" },
    );
    const viewport = await browser.execute(() => [innerWidth, innerHeight]);
    console.log(`Native viewport ${viewport.join(" × ")}`);
    await scenario(browser);
  } catch (error) {
    try {
      writeFileSync(
        "native-tagging-failure.html",
        await browser.getPageSource(),
      );
      await browser.saveScreenshot("native-tagging-failure.png");
    } catch (diagnosticError) {
      console.error(
        "Could not capture tagging failure diagnostics",
        diagnosticError,
      );
    }
    throw error;
  } finally {
    await browser.deleteSession();
  }
}

async function setTheme(browser, theme) {
  await click(browser, `${controls} button[aria-label="Settings"]`);
  await click(browser, settingsPage("appearance"));
  await click(browser, named("radio", theme));
  await (
    await browser.$(`html[data-theme="${theme.toLowerCase()}"]`)
  ).waitForExist({ timeout });
  await click(browser, 'button[data-responsive-navigation="settings-back"]');
}

async function createScopedGroup(browser) {
  await click(browser, `${controls} button[aria-label="Settings"]`);
  await click(browser, settingsPage("tags"));
  await click(browser, "button=New group");
  await (await visible(browser, groupForm)).setValue(stage);

  for (const name of [original, replacement]) {
    await click(browser, '[role="dialog"] button[aria-label^="Tags:"]');
    const search =
      '[role="dialog"][aria-label="Tags choices"] input[role="combobox"]';
    await (await visible(browser, search)).setValue(name);
    await click(
      browser,
      named("option", name === original ? name : `Create “${name}”`),
    );
    await browser.keys(["Escape"]);
    await visible(browser, search, false);
  }
  await click(browser, "button=Create group");
  await click(browser, `button[aria-label="${stage} actions"]`);
  await click(browser, named("menuitem", "Edit scope…"));
  for (const collection of ["Documents", "Files"]) {
    await click(
      browser,
      `//*[@role="dialog"]//label[normalize-space(.)="${collection}"]`,
    );
  }
  await click(browser, "button=Apply scope");
  await visible(browser, "button=Apply scope", false);
  const { groups } = run("tag-groups");
  const group = groups.find(({ name }) => name === stage);
  assert.deepEqual([...group.scope].sort(), ["documents", "files", "tickets"]);
  await click(browser, 'button[data-responsive-navigation="settings-back"]');
}

async function openLibrary(browser, name) {
  const selector = `//nav[@aria-label="Context"]//button[normalize-space(.)="${name}"]`;
  const button = await visible(browser, selector);
  // Restoring Projects and Plans can move sidebar rows during a desktop launch.
  await browser.execute((button) => button.focus(), button);
  await waitForFocus(browser, button, `Could not focus the ${name} navigation`);
  await browser.keys(["Enter"]);
  await visible(browser, `${selector}[@aria-current="page"]`);
}

async function makeRoomForSplitView(browser, narrowSelector) {
  const narrow = await browser.$(narrowSelector);
  if (!(await narrow.isExisting())) return;
  // On the scaled Windows display, collapsing the sidebar lets us exercise
  // browsing while the same reader or preview stays open beside the list.
  await click(browser, 'button[aria-label="Collapse sidebar"]');
  await narrow.waitForExist({ timeout, reverse: true });
}

async function searchLibrary(browser, navigator, name, query) {
  const input = `${navigator} input[aria-label="Search ${name}"]`;
  if (!(await (await browser.$(input)).isDisplayed()))
    await click(browser, `${navigator} button[aria-label="Search ${name}"]`);
  const field = await visible(browser, input);
  await browser.execute((field) => field.focus(), field);
  await waitForFocus(browser, field, `Could not focus Search ${name}`);
  // WebView2 can restore a React-controlled value after WebDriver's clear.
  // Native typing must replace the current query, even after changing views.
  if ((await field.getValue()) !== "") {
    await browser.keys(["Control", "a"]);
    await browser.keys(["Backspace"]);
    await browser.waitUntil(async () => (await field.getValue()) === "", {
      timeout,
      timeoutMsg: `Could not clear Search ${name}`,
    });
  }
  await field.addValue(query);
  await browser.waitUntil(async () => (await field.getValue()) === query, {
    timeout,
    timeoutMsg: `Search ${name} did not receive ${query}`,
  });
}

async function selectFilters(browser, navigator, dimensions) {
  await click(browser, `${navigator} button[aria-label="Filters"]`);
  await visible(browser, filterDialog);
  for (const [dimension, ...choices] of dimensions) {
    await click(browser, named("option", dimension, "Filters"));
    for (const choice of choices)
      await click(browser, named("option", choice, "Filters"));
    if (choices.length)
      await click(browser, `${filterDialog} button[aria-label="All filters"]`);
  }
  await click(browser, filterButton("Done"));
  await visible(browser, filterDialog, false);
}

async function clearFilters(browser, navigator) {
  await click(browser, `${navigator} button[aria-label="Filters"]`);
  await click(browser, filterButton("Clear all"));
  await click(browser, filterButton("Done"));
  await visible(browser, filterDialog, false);
}

async function groupBy(browser, navigator, label) {
  await click(browser, `${navigator} button[aria-label="Display"]`);
  const option = named("menuitemradio", label);
  await click(browser, option);
  await visible(browser, option, false);
}

async function expectGroupedRows(browser, library, total, row, count) {
  const group = `section[aria-label="${library} grouped by tag"]`;
  const status = await visible(browser, `${group} [role="status"]`);
  await browser.waitUntil(
    async () =>
      (await status.getText()) === total &&
      (await browser.$$(`${group} ${row}`)).length === count,
    { timeout, timeoutMsg: `Expected ${count} matching rows among ${total}` },
  );
}

async function checkDocumentBrowsing(browser) {
  await makeRoomForSplitView(
    browser,
    `[data-width~="max-879"] ${documentNavigator}`,
  );
  run("document", "tag", fixture.document, replacement);
  assert.deepEqual(
    run("document", "tags", fixture.document).sort(),
    revisedTags,
  );
  await searchLibrary(browser, documentNavigator, "Documents", "Tag QA");
  await selectFilters(browser, documentNavigator, [
    [stage, replacement, "No qa stage"],
  ]);
  await visible(browser, documentRow());
  await visible(browser, documentRow(fixture.untaggedDocument));
  await groupBy(browser, documentNavigator, "Group by tag");
  await expectGroupedRows(
    browser,
    "Documents",
    "2 Documents",
    documentRow(),
    revisedTags.length,
  );
  await visible(
    browser,
    `${reader} button[aria-label="Remove tag ${replacement}"]`,
  );
  assert.equal(
    await (await browser.$('input[aria-label="Search Documents"]')).getValue(),
    "Tag QA",
  );

  await selectFilters(browser, documentNavigator, [
    ["Other tags", "checklist"],
  ]);
  await expectGroupedRows(
    browser,
    "Documents",
    "1 Document",
    documentRow(),
    revisedTags.length,
  );
  await visible(browser, documentRow(fixture.untaggedDocument), false);
  await browser.saveScreenshot("native-tagging-document-filter-light.png");
  await clearFilters(browser, documentNavigator);
  await selectFilters(browser, documentNavigator, [["Untagged"]]);
  await expectGroupedRows(
    browser,
    "Documents",
    "1 Document",
    documentRow(fixture.untaggedDocument),
    1,
  );
  await visible(browser, documentRow(), false);
  console.log(
    "Document search and tag filters composed with group OR, empty and Untagged; grouping counted identities once",
  );
}

async function checkFileBrowsing(browser) {
  run("attachment", "tag", fixture.linkedImage, replacement);
  run("attachment", "tag", fixture.linkedImage, "reference");
  run("attachment", "tag", fixture.linkedText[0], replacement);
  await openLibrary(browser, "Files");
  const stack = `button[aria-label="${ticketTitle}, 5 files"]`;
  await visible(browser, stack);
  await makeRoomForSplitView(
    browser,
    '.attachment-workspace[data-narrow="true"]',
  );
  await selectFilters(browser, fileNavigator, [[stage, replacement]]);
  await visible(browser, fileRow(linkedImage));
  await visible(browser, fileRow("tag-qa-notes-1.txt"));
  await visible(browser, stack, false);
  await selectFilters(browser, fileNavigator, [["File type", "Pictures"]]);
  await visible(browser, fileRow("tag-qa-notes-1.txt"), false);
  await click(browser, fileRow(linkedImage));
  await expectImage(browser, linkedImage);
  await groupBy(browser, fileNavigator, "Group by tag");
  await expectGroupedRows(
    browser,
    "Files",
    "1 file",
    fileRowButton(linkedImage),
    2,
  );
  await expectImage(browser, linkedImage);
  await searchLibrary(browser, fileNavigator, "files", "notes");
  await expectGroupedRows(
    browser,
    "Files",
    "0 files",
    fileRowButton(linkedImage),
    0,
  );
  await searchLibrary(browser, fileNavigator, "files", "diagram");
  await expectGroupedRows(
    browser,
    "Files",
    "1 file",
    fileRowButton(linkedImage),
    2,
  );
  await browser.saveScreenshot("native-tagging-file-filter-dark.png");
  assert.deepEqual(run("attachment", "tags", fixture.linkedImage).sort(), [
    "reference",
    replacement,
  ]);
  await clearFilters(browser, fileNavigator);
  await groupBy(browser, fileNavigator, "Default grouping");
  console.log(
    "File filters reduced a five-member stack to one file; search, grouping and preview used the same identity",
  );
}

async function checkOverflow(browser) {
  const start = await visible(browser, documentRow());
  const row = await start.$("./ancestor::li");
  const more = await row.$(tagOverflowButton);
  await more.waitForDisplayed({ timeout });
  // Put focus at the row entrance. Arrow keys traverse the real native controls.
  await browser.execute((button) => button.focus(), start);
  for (let index = 0; index < 5 && !(await more.isFocused()); index += 1)
    await browser.keys(["ArrowRight"]);
  assert(
    await more.isFocused(),
    "ArrowRight did not reach the overflow button",
  );
  await visible(browser, overflow);
  await browser.saveScreenshot("native-tagging-document-overflow-light.png");
  await browser.keys(["Escape"]);
  await visible(browser, overflow, false);
  await waitForFocus(browser, more, "Closing overflow did not return focus");
  await more.waitForClickable({ timeout });
  await more.click();
  await visible(browser, overflow);
  await browser.keys(["Escape"]);
  await visible(browser, overflow, false);
}

async function expectImage(browser, name) {
  await browser.waitUntil(
    () =>
      browser.execute((name) => {
        const image = document.querySelector(
          `img.attachment-preview-image[alt="${name}"]`,
        );
        return (image?.naturalWidth ?? 0) > 0;
      }, name),
    { timeout, timeoutMsg: `The synthetic local image ${name} did not render` },
  );
}

async function openFileDetails(browser) {
  await openLibrary(browser, "Files");
  await searchLibrary(browser, fileNavigator, "files", unusedImage);
  await click(browser, fileRow());
  await expectImage(browser, unusedImage);
  if (!(await (await browser.$(details)).isDisplayed()))
    await click(
      browser,
      'section[aria-label="File preview"] button[aria-label="Details"]',
    );
  await visible(browser, details);
}

await withDesktop(async (browser) => {
  await setTheme(browser, "Light");
  await createScopedGroup(browser);
  await openLibrary(browser, "Documents");
  await checkOverflow(browser);
  await click(browser, documentRow());

  const search = await openTagPicker(browser, documentTagTrigger, "Edit tags");
  await visible(browser, named("option", original, "Edit tags"));
  await search.setValue(replacement);
  await visible(browser, named("option", replacement, "Edit tags"));
  await browser.keys(["ArrowDown"]);
  await browser.keys(["Enter"]);
  await expectGroupChangeNotice(browser, replacement);
  await expectTags(browser, "document", fixture.document, revisedTags);
  await visible(
    browser,
    `${reader} button[aria-label="Remove tag ${replacement}"]`,
  );
  await visible(
    browser,
    `${reader} button[aria-label="Remove tag ${original}"]`,
    false,
  );
  // Let the controlled field receive a native input event when clearing it.
  await waitForFocus(
    browser,
    search,
    "Typing a tag should retain search focus",
  );
  await browser.keys(["Control", "a"]);
  await browser.keys(["Backspace"]);
  await click(browser, named("option", "No qa stage", "Edit tags"));
  await expectGroupChangeNotice(browser);
  await expectTags(browser, "document", fixture.document, ordinary);
  await visible(
    browser,
    `${reader} button[aria-label="Remove tag ${replacement}"]`,
    false,
  );
  await browser.keys(["Escape"]);
  await visible(browser, picker, false);
  await waitForFocus(
    browser,
    await browser.$(documentTagTrigger),
    "Closing the picker did not return focus",
  );
  console.log(
    "Document group replacement by keyboard and clearing by pointer preserved ordinary tags",
  );

  await checkDocumentBrowsing(browser);
  await setTheme(browser, "Dark");
  await checkFileBrowsing(browser);
  await openFileDetails(browser);
  const editTags = await visible(browser, fileTagTrigger);
  await browser.execute((button) => button.focus(), editTags);
  await waitForFocus(
    browser,
    editTags,
    "The File tag trigger can receive focus",
  );
  await browser.keys(["i"]);
  await visible(browser, details);
  await openTagPicker(browser, fileTagTrigger, "Add tags");
  await click(browser, named("option", original, "Edit tags"));
  await expectGroupChangeNotice(browser, original);
  await expectTags(browser, "attachment", fixture.unusedImage, [original]);
  await browser.keys(["Escape"]);
  await visible(browser, picker, false);

  // Observe the CLI edit in the already-open Details, without a reload or reopen.
  run("attachment", "tag", fixture.unusedImage, replacement);
  assert.deepEqual(run("attachment", "tags", fixture.unusedImage), [
    replacement,
  ]);
  await visible(browser, fileTag(replacement));
  await visible(browser, fileTag(original), false);
  await expectImage(browser, unusedImage);
  await browser.saveScreenshot("native-tagging-file-details-dark.png");
  console.log(
    "CLI group replacement refreshed the open File Details and retained its image preview",
  );
});

await withDesktop(async (browser) => {
  await openFileDetails(browser);
  await visible(browser, fileTag(replacement));
  await openTagPicker(browser, fileTagTrigger, "Edit tags");
  await click(browser, named("option", "No qa stage", "Edit tags"));
  await expectGroupChangeNotice(browser);
  await expectTags(browser, "attachment", fixture.unusedImage, []);
  await visible(browser, fileTag(replacement), false);
  console.log(
    "File tags remained visible after desktop reopen and could be cleared from Details",
  );
});
