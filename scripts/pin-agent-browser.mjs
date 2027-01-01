// node scripts/pin-agent-browser.mjs <agent-browser version> <Chrome headless shell version>
//
// Downloads both archives of a pair into a new temporary folder, writes the size and hash of every
// file to pins.txt and prints the lines that install.rs and programs.rs take. Nothing is unpacked to
// disk and nothing is run.
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { gunzipSync, inflateRawSync } from "node:zlib";

const PINS = new URL(
  "../crates/ticketd-browser-use/src/pins.txt",
  import.meta.url,
);
// The driver's package carries no licence text, so ticketd keeps a copy and lays it beside the driver.
const LICENCE = new URL(
  "../crates/ticketd-browser-use/src/agent-browser-LICENSE",
  import.meta.url,
);
const SHELL = "chrome-headless-shell-win64/";

const [driver, browser] = process.argv.slice(2);
if (
  ![driver, browser].every((version) => /^\d+(\.\d+)+$/.test(version ?? ""))
) {
  console.error(
    "Usage: node scripts/pin-agent-browser.mjs <driver version> <browser version>",
  );
  process.exit(1);
}

const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");
const folder = mkdtempSync(join(tmpdir(), "pin-agent-browser-"));

async function fetched(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  writeFileSync(join(folder, url.slice(url.lastIndexOf("/") + 1)), bytes);
  return { url, bytes };
}

/** The plain files of a .tgz, each as [name, content]. */
function* tarFiles(archive) {
  const tar = gunzipSync(archive);
  const text = (from, length) =>
    tar.toString("utf8", from, from + length).split("\0")[0];
  for (let at = 0; at < tar.length && tar[at] !== 0;) {
    const size = parseInt(text(at + 124, 12), 8);
    if (!["0", ""].includes(text(at + 156, 1)))
      throw new Error("The driver's archive holds more than plain files");
    yield [text(at, 100), tar.subarray(at + 512, at + 512 + size)];
    at += 512 + Math.ceil(size / 512) * 512;
  }
}

/** The files of a .zip, each as [name, content]. */
function* zipFiles(zip) {
  const end = zip.lastIndexOf(Buffer.from("PK\x05\x06"));
  let at = zip.readUInt32LE(end + 16);
  for (let left = zip.readUInt16LE(end + 10); left > 0; left--) {
    const method = zip.readUInt16LE(at + 10);
    const packed = zip.readUInt32LE(at + 20);
    const nameLength = zip.readUInt16LE(at + 28);
    const local = zip.readUInt32LE(at + 42);
    const name = zip.toString("utf8", at + 46, at + 46 + nameLength);
    at +=
      46 + nameLength + zip.readUInt16LE(at + 30) + zip.readUInt16LE(at + 32);
    if (name.endsWith("/")) continue;
    if (method !== 0 && method !== 8) throw new Error(`${name}: packed oddly`);
    const from =
      local + 30 + zip.readUInt16LE(local + 26) + zip.readUInt16LE(local + 28);
    const content = zip.subarray(from, from + packed);
    yield [name, method === 8 ? inflateRawSync(content) : content];
  }
}

const line = ([name, content]) =>
  `${sha256(content)} ${content.length} ${name}\n`;

const npm = await fetched(
  `https://registry.npmjs.org/@agent-browser/cli-win32-x64-msvc/-/cli-win32-x64-msvc-${driver}.tgz`,
);
const google = await fetched(
  `https://storage.googleapis.com/chrome-for-testing-public/${browser}/win64/chrome-headless-shell-win64.zip`,
);

const names = {
  "package/bin/agent-browser.exe": "agent-browser/agent-browser.exe",
  "package/README.md": "agent-browser/README.md",
};
const found = new Map(tarFiles(npm.bytes));
found.delete("package/package.json");
const driverLines = Object.entries(names).map(([from, to]) => {
  const content = found.get(from);
  if (!content) throw new Error(`The driver's archive lacks ${from}`);
  found.delete(from);
  return line([to, content]);
});
if (found.size > 0)
  throw new Error(`New in the driver's archive: ${[...found.keys()]}`);

const shell = [...zipFiles(google.bytes)].sort(([a], [b]) => (a < b ? -1 : 1));
if (shell.some(([name]) => !name.startsWith(SHELL) || name.includes("..")))
  throw new Error("The browser's archive holds a file outside its folder");

driverLines.push(line(["agent-browser/LICENSE", readFileSync(LICENCE)]));

writeFileSync(PINS, [...driverLines, ...shell.map(line)].join(""));

const part = (field, maker, { url, bytes }) => `            ${field}: Part {
                maker: "${maker}",
                url: "${url}".to_owned(),
                sha256: "${sha256(bytes)}".to_owned(),
                size: ${String(bytes.length).replace(/\B(?=(\d{3})+$)/g, "_")},
            },`;
console.log(`The archives are in ${folder}
pins.txt is written.

install.rs, Pair::pinned:
            name: "agent-browser-${driver}_headless-shell-${browser}",
${part("driver", "npm", npm)}
${part("browser", "Google", google)}

programs.rs:
/// Every file of agent-browser ${driver} and of Chrome headless shell ${browser}: SHA-256, size, path.
    pub(crate) const BROWSER_VERSION: &str = "${browser}";`);
