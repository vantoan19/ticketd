#!/usr/bin/env node
// Offline repository documentation checks:
// 1. Relative Markdown links and #heading anchors across tracked and new .md files.
// 2. Unique 4-digit ADR numbers under docs/adr/.
// 3. Size cap on root and docs/ files so binaries and review exports stay out of Git.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

export const DEFAULT_MAX_BYTES = 512_000;
export const DEFAULT_SIZE_ALLOWLIST = new Set([
  "Cargo.lock",
  "package-lock.json",
]);

const SKIP_DIRS = new Set([
  ".git",
  ".local",
  "node_modules",
  "target",
  "vendor",
]);

function isIgnoredPath(rel) {
  const parts = rel.split("/");
  if (parts.some((p) => SKIP_DIRS.has(p) || p === "dist")) return true;
  if (rel.startsWith("apps/docs/build/")) return true;
  return false;
}

function listFiles(rootDir) {
  try {
    const out = execFileSync(
      "git",
      ["ls-files", "-z", "--cached", "--others", "--exclude-standard"],
      { cwd: rootDir, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] },
    );
    return out
      .split("\0")
      .filter(Boolean)
      .filter((rel) => !isIgnoredPath(rel))
      .filter((rel) => existsSync(path.join(rootDir, rel)));
  } catch {
    const found = [];
    const walk = (dir, prefix) => {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
        if (isIgnoredPath(rel)) continue;
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) walk(full, rel);
        else if (entry.isFile()) found.push(rel);
      }
    };
    walk(rootDir, "");
    return found;
  }
}

export function slugifyHeading(raw) {
  let text = raw.trim();
  // Strip optional Fumadocs custom id suffix: "Heading [#custom-id]"
  text = text.replace(/\s+\[#[^\]]+\]\s*$/, "");
  // Strip HTML tags (e.g. inline anchors <a id="..."></a>)
  text = text.replace(/<[^>]+>/g, "");
  // Unwrap inline markdown links and images: [label](url) -> label
  text = text.replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1");
  // Remove inline code backticks and emphasis markers
  text = text.replace(/[`*_~]/g, "");
  return text
    .toLowerCase()
    .replace(/[^\p{L}\p{N} -]/gu, "")
    .trim()
    .replace(/ /g, "-");
}

function stripNonLinkRegions(markdown) {
  const lines = markdown.split(/\r?\n/);
  const out = [];
  let fence = null;
  for (const line of lines) {
    const trimmed = line.trimStart();
    if (!fence) {
      const m = trimmed.match(/^(`{3,}|~{3,})/);
      if (m) {
        fence = { char: m[1][0], len: m[1].length };
        out.push("");
        continue;
      }
      // Strip HTML comments and inline code spans on non-fenced lines.
      const cleaned = line
        .replace(/<!--.*?-->/g, "")
        .replace(/(`+)[^`]*?\1/g, "");
      out.push(cleaned);
    } else {
      const closeRe = new RegExp(`^${fence.char}{${fence.len},}\\s*$`);
      if (closeRe.test(trimmed)) fence = null;
      out.push("");
    }
  }
  return out.join("\n");
}

export function collectAnchors(markdown) {
  const anchors = new Set();
  const counts = new Map();
  const lines = markdown.split(/\r?\n/);
  let fence = null;
  for (const line of lines) {
    const trimmed = line.trimStart();
    if (!fence) {
      const m = trimmed.match(/^(`{3,}|~{3,})/);
      if (m) {
        fence = { char: m[1][0], len: m[1].length };
        continue;
      }
    } else {
      const closeRe = new RegExp(`^${fence.char}{${fence.len},}\\s*$`);
      if (closeRe.test(trimmed)) fence = null;
      continue;
    }

    for (const m of line.matchAll(/\b(?:id|name)="([^"]+)"/g)) {
      anchors.add(m[1]);
    }
    const heading = line.match(/^#{1,6}\s+(.+?)\s*#*\s*$/);
    if (!heading) continue;
    const raw = heading[1];
    const custom = raw.match(/\[#([^\]]+)\]\s*$/);
    if (custom) anchors.add(custom[1]);
    const base = slugifyHeading(raw);
    if (!base) continue;
    const seen = counts.get(base) ?? 0;
    counts.set(base, seen + 1);
    anchors.add(seen === 0 ? base : `${base}-${seen}`);
  }
  return anchors;
}

function parseLinkTarget(raw) {
  let target = raw.trim();
  if (target.startsWith("<")) {
    const end = target.indexOf(">");
    if (end !== -1) target = target.slice(1, end).trim();
  } else {
    const ws = target.search(/\s/);
    if (ws !== -1) target = target.slice(0, ws);
  }
  return target;
}

export function checkDocs(
  rootDir,
  {
    maxBytes = DEFAULT_MAX_BYTES,
    sizeAllowlist = DEFAULT_SIZE_ALLOWLIST,
    files = null,
  } = {},
) {
  const errors = [];
  const allFiles = (files ?? listFiles(rootDir)).map((f) =>
    f.replace(/\\/g, "/"),
  );
  const mdFiles = allFiles.filter((f) => f.endsWith(".md"));
  const anchorCache = new Map();

  const getAnchors = (fullPath) => {
    if (!anchorCache.has(fullPath)) {
      const text = readFileSync(fullPath, "utf8");
      anchorCache.set(fullPath, collectAnchors(text));
    }
    return anchorCache.get(fullPath);
  };

  // 1. Relative Markdown links and heading anchors.
  const linkRe = /!?\[[^\]]*\]\(([^)]+)\)/g;
  for (const rel of mdFiles) {
    const full = path.join(rootDir, rel);
    if (!existsSync(full)) continue;
    const raw = readFileSync(full, "utf8");
    const cleaned = stripNonLinkRegions(raw);
    const dir = path.dirname(full);

    for (const m of cleaned.matchAll(linkRe)) {
      const target = parseLinkTarget(m[1]);
      if (!target) continue;
      if (/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(target)) continue;
      if (target.startsWith("//") || target.startsWith("/")) continue;
      if (target.includes("<") || target.includes(">")) continue;

      const hashIdx = target.indexOf("#");
      const rawPath = hashIdx === -1 ? target : target.slice(0, hashIdx);
      const fragment = hashIdx === -1 ? "" : target.slice(hashIdx + 1);

      const resolved = rawPath ? path.resolve(dir, rawPath) : full;
      if (!existsSync(resolved)) {
        errors.push(`${rel}: broken link (${target})`);
        continue;
      }

      if (fragment && resolved.endsWith(".md") && statSync(resolved).isFile()) {
        let decoded = fragment;
        try {
          decoded = decodeURIComponent(fragment);
        } catch {
          // Keep literal fragment if not valid percent-encoding.
        }
        const anchors = getAnchors(resolved);
        if (!anchors.has(decoded)) {
          errors.push(`${rel}: broken anchor (${target})`);
        }
      }
    }
  }

  // 2. Unique 4-digit ADR numbers under docs/adr/.
  const adrFiles = allFiles
    .filter((f) => f.startsWith("docs/adr/") && f.endsWith(".md"))
    .filter((f) => !f.slice("docs/adr/".length).includes("/"))
    .filter((f) => f !== "docs/adr/README.md")
    .sort();
  const adrNumbers = new Map();
  for (const rel of adrFiles) {
    const name = path.basename(rel);
    const match = name.match(/^(\d{4})-[a-z0-9-]+\.md$/);
    if (!match) {
      errors.push(`${rel}: ADR filename must match NNNN-slug.md`);
      continue;
    }
    const num = match[1];
    const prev = adrNumbers.get(num);
    if (prev) {
      errors.push(
        `${rel}: duplicate ADR number ${num} (already used by ${prev})`,
      );
    } else {
      adrNumbers.set(num, rel);
    }
  }

  // 3. Size cap on docs/ and root-level files.
  for (const rel of allFiles) {
    const isRootFile = !rel.includes("/");
    const isDocsFile = rel.startsWith("docs/");
    if (!isRootFile && !isDocsFile) continue;
    if (sizeAllowlist.has(rel)) continue;
    const full = path.join(rootDir, rel);
    if (!existsSync(full)) continue;
    const st = statSync(full);
    if (st.isFile() && st.size > maxBytes) {
      errors.push(
        `${rel}: ${st.size} bytes exceeds ${maxBytes}-byte limit (keep large exports/binaries out of Git or allowlist explicitly)`,
      );
    }
  }

  return {
    checkedMarkdownFiles: mdFiles.length,
    checkedAdrs: adrFiles.length,
    errors,
  };
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href
) {
  const rootDir = process.argv[2]
    ? path.resolve(process.argv[2])
    : process.cwd();
  const result = checkDocs(rootDir);
  if (result.errors.length > 0) {
    for (const err of result.errors) console.error(`docs-check: ${err}`);
    process.exitCode = 1;
  } else {
    console.log(
      `Docs check passed: ${result.checkedMarkdownFiles} Markdown files, ${result.checkedAdrs} unique ADRs.`,
    );
  }
}
