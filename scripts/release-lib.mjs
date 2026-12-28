// Shared by the release scripts: version files and changelog text. Pure where
// it can be, so scripts/release-lib.test.ts can cover it without git or disk.
import { readFileSync, writeFileSync } from "node:fs";

/** X.Y.Z, optionally with a pre-release like -beta.1. */
export const VERSION_RE = /^\d+\.\d+\.\d+(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?$/;

export function assertVersion(v) {
  if (!VERSION_RE.test(v)) throw new Error(`"${v}" is not a version like 1.2.3 or 1.2.3-beta.1`);
  return v;
}

/** The first `version = "..."` inside the [package] table of a Cargo.toml. */
export function cargoTomlVersion(text) {
  const pkg = /\[package\][\s\S]*?(?=\n\[|$)/.exec(text)?.[0] ?? "";
  return /^version\s*=\s*"([^"]+)"/m.exec(pkg)?.[1] ?? null;
}

export function setCargoTomlVersion(text, v) {
  return text.replace(/(\[package\][\s\S]*?\nversion\s*=\s*")[^"]+(")/, `$1${v}$2`);
}

/** The version of the `name` package in a Cargo.lock. */
export function cargoLockVersion(text, name) {
  return new RegExp(`\\[\\[package\\]\\]\\nname = "${name}"\\nversion = "([^"]+)"`).exec(text)?.[1] ?? null;
}

export function setCargoLockVersion(text, name, v) {
  return text.replace(new RegExp(`(\\[\\[package\\]\\]\\nname = "${name}"\\nversion = ")[^"]+(")`), `$1${v}$2`);
}

/** The app's version in package-lock.json: it is there twice, and both must agree. */
export function npmLockVersion(text) {
  const lock = JSON.parse(text);
  const own = lock.packages?.[""]?.version;
  return own === lock.version ? own : `${lock.version} and ${own}`;
}

export function setNpmLockVersion(text, v) {
  const lock = JSON.parse(text);
  lock.version = v;
  lock.packages[""].version = v;
  return JSON.stringify(lock, null, 2) + "\n";
}

const FILES = {
  tauri: "src-tauri/tauri.conf.json",
  pkg: "package.json",
  npmLock: "package-lock.json",
  cargo: "src-tauri/Cargo.toml",
  lock: "src-tauri/Cargo.lock",
};

/** The version each file carries now. */
export function readVersions(root = ".") {
  const read = (f) => readFileSync(`${root}/${f}`, "utf8");
  return {
    [FILES.tauri]: JSON.parse(read(FILES.tauri)).version,
    [FILES.pkg]: JSON.parse(read(FILES.pkg)).version,
    [FILES.npmLock]: npmLockVersion(read(FILES.npmLock)),
    [FILES.cargo]: cargoTomlVersion(read(FILES.cargo)),
    [FILES.lock]: cargoLockVersion(read(FILES.lock), "photo-archive-syncer"),
  };
}

/** Write `v` into all five files; JSON files keep their formatting. */
export function writeVersion(v, root = ".") {
  assertVersion(v);
  const path = (f) => `${root}/${f}`;
  for (const f of [FILES.tauri, FILES.pkg]) {
    const text = readFileSync(path(f), "utf8");
    const next = text.replace(/("version"\s*:\s*")[^"]+(")/, `$1${v}$2`);
    if (next === text && JSON.parse(text).version !== v) throw new Error(`no version field found in ${f}`);
    writeFileSync(path(f), next);
  }
  writeFileSync(path(FILES.npmLock), setNpmLockVersion(readFileSync(path(FILES.npmLock), "utf8"), v));
  writeFileSync(path(FILES.cargo), setCargoTomlVersion(readFileSync(path(FILES.cargo), "utf8"), v));
  writeFileSync(path(FILES.lock), setCargoLockVersion(readFileSync(path(FILES.lock), "utf8"), "photo-archive-syncer", v));
}

/** Throws unless every file carries the same version (and `expected`, when given). */
export function checkVersions(root = ".", expected) {
  const found = readVersions(root);
  const all = Object.entries(found);
  const want = expected ?? all[0][1];
  const bad = all.filter(([, v]) => v !== want);
  if (bad.length) throw new Error(`version mismatch, expected ${want}:\n` + bad.map(([f, v]) => `  ${f}: ${v}`).join("\n"));
  return want;
}

const GROUPS = [
  ["feat", "Features"],
  ["fix", "Fixes"],
  ["perf", "Performance"],
  ["other", "Changes"],
];
const LEFT_OUT = new Set(["chore", "docs", "test", "refactor", "style", "ci", "build", "revert"]);

/**
 * Group one-line commit subjects by conventional-commit type. Chores, docs,
 * tests, refactors, style and release commits are left out of the notes. Most
 * subjects here read "Viewer: what changed"; those are listed under Changes.
 */
export function groupCommits(subjects) {
  const out = Object.fromEntries(GROUPS.map(([k]) => [k, []]));
  for (const s of subjects) {
    const m = /^(\w+)(?:\(([^)]*)\))?(!)?:\s*(.+)$/.exec(s);
    if (m && LEFT_OUT.has(m[1])) continue;
    if (!m || !(m[1] in out) || m[1] === "other") {
      const area = /^([A-Z][\w &/-]{0,30}): (.+)$/.exec(s);
      out.other.push(area ? `**${area[1]}:** ${area[2]}` : s);
      continue;
    }
    out[m[1]].push(m[2] ? `**${m[2]}:** ${m[4]}` : m[4]);
  }
  return out;
}

/** A "## vX.Y.Z (date)" section of the changelog. */
export function renderSection(version, date, subjects) {
  const g = groupCommits(subjects);
  const body = GROUPS.filter(([k]) => g[k].length)
    .map(([k, title]) => `### ${title}\n\n${g[k].map((l) => `- ${l}`).join("\n")}`)
    .join("\n\n");
  return `## v${version} (${date})\n\n${body || "Maintenance and internal changes."}\n`;
}

/** The text of the `## vX.Y.Z` section in a changelog, or null. */
export function sectionOf(changelog, version) {
  const start = changelog.indexOf(`## v${version} `);
  if (start < 0) return null;
  const rest = changelog.slice(start);
  const next = rest.indexOf("\n## ", 3);
  return (next < 0 ? rest : rest.slice(0, next)).trim() + "\n";
}

/**
 * The updater's latest.json: one entry per platform with the bundle's URL and
 * the contents of its .sig file. `platforms` maps "linux-x86_64" and friends to
 * { url, signature }.
 */
export function updateFeed({ version, notes = "", date, platforms }) {
  assertVersion(version);
  const keys = Object.keys(platforms);
  if (!keys.length) throw new Error("no platforms given");
  for (const k of keys) {
    const p = platforms[k];
    if (!/^(linux|darwin)-(x86_64|aarch64)$/.test(k)) throw new Error(`unknown platform "${k}"`);
    if (!p.url || !p.signature) throw new Error(`platform ${k} needs a url and a signature`);
  }
  return { version, notes, pub_date: new Date(date).toISOString(), platforms };
}
