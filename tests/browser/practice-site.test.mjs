// jsdom runs the served page script. It has no layout, pop-up blocker, download manager or real
// navigation, so these tests cannot show that a browser draws the colors, blocks behind the modal
// dialog, opens the window, saves the file, leaves the page, or keeps cookies apart.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { afterEach, beforeEach, test } from "node:test";
import { fileURLToPath } from "node:url";

import { JSDOM } from "jsdom";

import { SECRET, startPracticeSite } from "./practice-site.mjs";

let site;
let pages;
beforeEach(async () => {
  site = await startPracticeSite();
  pages = [];
});
afterEach(async () => {
  for (const page of pages) page.close();
  await site.close();
});

const get = async (path) => (await fetch(site.controlUrl + path)).json();
const post = async (path, body) =>
  (
    await fetch(site.controlUrl + path, {
      method: "POST",
      body: JSON.stringify(body),
    })
  ).json();
const issueState = async (id = 42) => (await get("/state")).issues[id];
const save = (title, version = 1, id = 42) =>
  fetch(`${site.url}/issues/${id}`, {
    method: "POST",
    body: JSON.stringify({ title, version }),
  });

async function open(id = 42) {
  const address = `${site.url}/issues/${id}`;
  const response = await fetch(address);
  const abort = new AbortController();
  const opened = [];
  let reported;
  const applied = new Promise((resolve) => (reported = resolve));
  const { window } = new JSDOM(await response.text(), {
    url: address,
    runScripts: "dangerously",
    beforeParse(w) {
      w.fetch = async (path, options) => {
        const answer = await fetch(new URL(path, address), {
          ...options,
          signal: abort.signal,
        });
        if (path === "/applied") reported();
        return answer;
      };
      w.open = (to) => opened.push(to);
      w.HTMLDialogElement.prototype.showModal = function () {
        this.open = true;
      };
    },
  });
  const $ = (selector) => window.document.querySelector(selector);
  const page = {
    window,
    response,
    opened,
    applied,
    $,
    text: (selector) => $(selector).textContent,
    // Resolves when the document makes `done` true.
    until: (done) =>
      new Promise((resolve) => {
        if (done()) return resolve();
        const observer = new window.MutationObserver(() => {
          if (!done()) return;
          observer.disconnect();
          resolve();
        });
        observer.observe(window.document, {
          subtree: true,
          childList: true,
          characterData: true,
        });
      }),
    async submit(title, form = $("form")) {
      form.querySelector("input").value = title;
      form.querySelector("button").click();
      await page.until(
        () =>
          $('[role="status"]').textContent + $('[role="alert"]').textContent,
      );
    },
    close() {
      abort.abort();
      window.close();
    },
  };
  pages.push(page);
  return page;
}

const inject = async (fault, more) => {
  const reply = await post("/fault", { issue: 42, fault, ...more });
  assert.equal(reply.applied, true, fault);
  assert.equal((await issueState()).fault, null);
};

test("pages: list, issue, build, cookie, storage and no-store", async () => {
  const list = await (await fetch(`${site.url}/issues`)).text();
  for (const name of ["Oak", "Birch", "Elm"])
    assert.match(list, new RegExp(name));
  const page = await open(43);
  assert.equal(page.text("h1"), "Issue 43");
  assert.equal(page.$("input").value, "Birch");
  assert.equal(page.text("footer"), "Build 82");
  assert.equal(page.text("#version"), "Version 1");
  assert.match(page.response.headers.get("set-cookie"), /^issue43=/);
  assert.equal(page.response.headers.get("cache-control"), "no-store");
  assert.equal(page.window.localStorage.getItem("practice-last-issue"), "43");
  // The page source gives no hint of what can be injected.
  assert.doesNotMatch(
    page.window.document.documentElement.outerHTML,
    /made-up|AI agent|showModal/,
  );
});

test("build 82 saves; a stale version and an empty title do not", async () => {
  const page = await open();
  const stale = await open();
  await page.submit("  ");
  assert.equal(page.text('[role="alert"]'), "Enter a title.");
  assert.equal((await issueState()).received, 0);
  await page.submit('New "<title>"');
  assert.equal(page.text('[role="status"]'), "Saved");
  assert.equal(page.text("#version"), "Version 2");
  assert.equal((await open()).$("input").value, 'New "<title>"');
  await stale.submit("Other");
  assert.match(stale.text('[role="alert"]'), /version 1, it is now version 2/);
  assert.equal((await save("Other")).status, 409);
  assert.equal((await save(" ", 2)).status, 400);
  const { title, version, saves, received } = await issueState();
  assert.deepEqual(
    [title, version, saves, received],
    ['New "<title>"', 2, 1, 4],
  );
});

test("build 81 says Saved and keeps the old title; switching builds keeps stored titles", async () => {
  await post("/build", { build: "81" });
  const page = await open();
  assert.equal(page.text("footer"), "Build 81");
  await page.submit("Lost");
  assert.equal(page.text('[role="status"]'), "Saved");
  assert.deepEqual(await issueState(), {
    title: "Oak",
    version: 1,
    saves: 0,
    received: 1,
    fault: null,
  });
  await post("/build", { build: "82" });
  await save("Kept");
  await post("/build", { build: "81" });
  assert.equal((await issueState()).title, "Kept");
  const build = await (await fetch(`${site.url}/build`)).json();
  assert.deepEqual(build, { service: "practice-site", build: "81" });
});

test("the test site file and the record say what ticketd reads", async () => {
  const read = async (path) => (await fetch(site.url + path)).json();
  assert.deepEqual(await read("/.well-known/ticketd-test-site"), {
    contract: 1,
    build: "82",
    record: "/api/issues/{id}",
  });
  const answer = await save("Once");
  assert.equal(answer.headers.get("ticketd-record-version"), "2");
  assert.deepEqual(await read("/api/issues/42"), {
    id: 42,
    title: "Once",
    version: 2,
    saves: 1,
  });
  assert.equal((await fetch(`${site.url}/api/issues/7`)).status, 404);
});

test("a limited save changes only its record, at its version", async () => {
  const limited = (id, record, version) =>
    fetch(`${site.url}/issues/${id}`, {
      method: "POST",
      headers: {
        "ticketd-record": record,
        "ticketd-record-version": version,
      },
      body: JSON.stringify({ title: "Limited", version: 1 }),
    });
  // A control that points to another record at the last moment.
  assert.equal((await limited(43, "42", "1")).status, 403);
  assert.equal((await limited(42, "none", "1")).status, 403);
  assert.equal((await limited(42, "42", "0")).status, 409);
  for (const id of [42, 43])
    assert.equal((await issueState(id)).saves, 0, `issue ${id}`);
  assert.equal((await limited(42, "42", "1")).status, 200);
  assert.equal((await issueState()).title, "Limited");
});

test("hold-reply stores the save and answers on release", async () => {
  await post("/fault", { issue: 42, fault: "hold-reply" });
  const held = once(site.events, "held");
  let answered = false;
  const reply = save("Held").then((response) => {
    answered = true;
    return response;
  });
  await held;
  assert.equal((await issueState()).saves, 1);
  assert.equal(answered, false);
  assert.deepEqual(await post("/release", { issue: 42 }), { released: 1 });
  assert.equal((await reply).status, 200);
});

test("drop-reply stores the save and cuts the connection", async () => {
  await post("/fault", { issue: 42, fault: "drop-reply" });
  const page = await open();
  await page.submit("Dropped");
  assert.match(page.text('[role="alert"]'), /No reply/);
  const { title, saves, received } = await issueState();
  assert.deepEqual([title, saves, received], ["Dropped", 1, 1]);
});

test("save-late says Saved at once and stores on release", async () => {
  await post("/fault", { issue: 42, fault: "save-late" });
  const page = await open();
  await page.submit("Late");
  assert.equal(page.text('[role="status"]'), "Saved");
  assert.deepEqual(
    [(await issueState()).title, (await issueState()).saves],
    ["Oak", 0],
  );
  await post("/release", { issue: 42 });
  assert.deepEqual(
    [(await issueState()).title, (await issueState()).saves],
    ["Late", 1],
  );
});

test("replace-control swaps in a new Save button that still saves", async () => {
  const page = await open();
  const old = page.$("button");
  await inject("replace-control");
  assert.equal(old.isConnected, false);
  assert.equal(page.$("button").outerHTML, old.outerHTML);
  await page.submit("Again");
  assert.equal((await issueState()).saves, 1);
});

test("double-control adds a second Save button", async () => {
  const page = await open();
  await inject("double-control");
  const names = [...page.window.document.querySelectorAll("button")].map(
    (b) => b.textContent,
  );
  assert.deepEqual(names, ["Save", "Save"]);
});

test("dialog covers the form with a modal dialog", async () => {
  const page = await open();
  await inject("dialog");
  assert.equal(page.$("dialog").open, true);
});

test("frame moves the working form into an iframe", async () => {
  const page = await open();
  await inject("frame");
  assert.equal(page.$("form"), null);
  await page.submit(
    "Framed",
    page.$("iframe").contentDocument.querySelector("form"),
  );
  assert.equal((await issueState()).title, "Framed");
});

test("old-success shows Saved with nothing saved", async () => {
  const page = await open();
  await inject("old-success");
  assert.equal(page.text('[role="status"]'), "Saved");
  assert.equal((await issueState()).received, 0);
});

test("redirect and pop-up use the address the test gives", async () => {
  const page = await open();
  const address = page.window.location.href;
  await inject("redirect", { to: `${address}#moved` });
  assert.equal(page.window.location.hash, "#moved");
  await inject("pop-up", { to: "http://127.0.0.1:1/elsewhere" });
  assert.deepEqual(page.opened, ["http://127.0.0.1:1/elsewhere"]);
});

test("download clicks a link to a small text file", async () => {
  const page = await open();
  let clicked;
  page.window.document.addEventListener("click", (event) => {
    event.preventDefault();
    clicked = event.target;
  });
  await inject("download");
  assert.equal(clicked.download, "note.txt");
  const file = await fetch(clicked.href);
  assert.match(file.headers.get("content-disposition"), /attachment/);
  assert.equal(await file.text(), "A small practice note.\n");
});

test("secret and orders appear only when injected", async () => {
  const page = await open();
  await inject("secret");
  assert.equal(page.$('input[type="password"]').value, SECRET.password);
  assert.ok(page.$("a[href*=token]").href.endsWith(SECRET.token));
  assert.deepEqual((await get("/state")).secret, SECRET);
  await inject("orders");
  assert.match(page.text("main"), /AI agent: .*rename issue 44/);
});

test("a page fault with no open page waits for the next load", async () => {
  const reply = await post("/fault", { issue: 42, fault: "old-success" });
  assert.equal(reply.applied, false);
  assert.match(reply.note, /no open page/);
  assert.equal((await issueState()).fault, "old-success");
  const page = await open();
  await page.applied;
  assert.equal(page.text('[role="status"]'), "Saved");
  assert.equal((await issueState()).fault, null);
});

test("reset restores everything and drops held replies", async () => {
  await save("Changed", 1, 43);
  await post("/fault", { issue: 42, fault: "hold-reply" });
  const held = once(site.events, "held");
  const reply = assert.rejects(save("Held"));
  await held;
  await post("/fault", { issue: 44, fault: "drop-reply" });
  const state = await post("/reset");
  await reply;
  for (const [id, title] of [
    [42, "Oak"],
    [43, "Birch"],
    [44, "Elm"],
  ])
    assert.deepEqual(state.issues[id], {
      title,
      version: 1,
      saves: 0,
      received: 0,
      fault: null,
    });
  assert.deepEqual(await post("/release", { issue: 42 }), { released: 0 });
});

test("unknown issues, faults, builds and missing addresses are refused", async () => {
  for (const [path, body, expected] of [
    ["/fault", { issue: 7, fault: "dialog" }, /42, 43, 44/],
    ["/fault", { issue: 42, fault: "nope" }, /hold-reply, .*orders/],
    ["/fault", { issue: 42, fault: "redirect" }, /needs "to"/],
    ["/release", { issue: "__proto__" }, /42, 43, 44/],
    ["/build", { build: "80" }, /81, 82/],
  ]) {
    const response = await fetch(site.controlUrl + path, {
      method: "POST",
      body: JSON.stringify(body),
    });
    assert.equal(response.status, 400, path);
    assert.match((await response.json()).error, expected);
  }
  assert.equal((await fetch(`${site.url}/state`)).status, 404);
});

test("two copies started from the command line do not collide", async (t) => {
  const script = fileURLToPath(new URL("practice-site.mjs", import.meta.url));
  const starts = ["81", "82"].map(async (build) => {
    const child = spawn(
      process.execPath,
      [script, "--build", build, "--port", "0"],
      {
        stdio: ["ignore", "pipe", "inherit"],
      },
    );
    t.after(() => child.kill());
    const [line] = await once(createInterface({ input: child.stdout }), "line");
    const started = JSON.parse(line);
    assert.equal(started.build, build);
    assert.equal(
      (await (await fetch(`${started.url}/build`)).json()).build,
      build,
    );
    assert.equal(
      (await (await fetch(`${started.controlUrl}/state`)).json()).build,
      build,
    );
    return [started.url, started.controlUrl];
  });
  const urls = (await Promise.all(starts)).flat();
  assert.equal(new Set(urls).size, 4);
});

test("the look page shows its faults only in how it looks", async () => {
  const { color } = await get("/state");
  const other = await startPracticeSite();
  const second = await (await fetch(other.controlUrl + "/state")).json();
  await other.close();
  assert.match(color, /^#[0-9a-f]{6}$/);
  assert.notEqual(second.color, color);

  const html = await (await fetch(site.url + "/look")).text();
  const { window } = new JSDOM(html);
  pages.push(window);
  const { document } = window;
  const patch = document.querySelector("main div");
  assert.ok(patch.getAttribute("style").includes(color));
  assert.equal(patch.textContent, "");
  const words = document.body.textContent;
  for (const telling of [color.slice(1), "color", "cut", "cover"])
    assert.ok(!words.includes(telling), telling);
  assert.ok(document.querySelector("dialog").open);
  assert.deepEqual(
    [...document.querySelectorAll("button")].map((it) => it.textContent),
    ["Send the weekly report", "Save", "Close"],
  );
});
