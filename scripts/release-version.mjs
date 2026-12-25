#!/usr/bin/env node
// Says which version a release build has, and stops a release whose numbers do not agree:
//   node scripts/release-version.mjs [--tag vX.Y.Z] [--repository OWNER/NAME] [--root DIR]
// Prints the version (X.Y.Z) on stdout. Exits 1 and names every problem when
//   - Cargo.toml ([workspace.package] version, the one the app reads), desktop/package.json,
//     desktop/package-lock.json and the app's entry in Cargo.lock do not all say the same version,
//   - desktop/src-tauri/tauri.conf.json sets a version of its own that differs,
//   - with --tag: the tag is not "v" + that version, or CHANGELOG.md has no part "## X.Y.Z" for it,
//     or the About links are still switched off (REPOSITORY_PUBLISHED in desktop/src-tauri/src/about.rs),
//     or the third-party notices are missing (desktop/src-tauri/THIRD-PARTY-NOTICES.txt),
//     or a page of the repository (every .md and .html file) still says that nothing is released or that
//     there is no download. Each such line is named. Words inside a code span or a code block of a Markdown
//     file are a mention, not a statement, and do not count.
//   - with --repository OWNER/NAME: the app would not ask that repository for updates (the address in
//     plugins.updater.endpoints of tauri.conf.json and in scripts/latest-json.mjs). Letter case is ignored,
//     as GitHub ignores it.
// The release workflow never rewrites a version: what is tagged is what is built.
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { REPOSITORY, VERSION, changelogNotes } from './latest-json.mjs';

/** The file every installed app reads, below a repository's address. */
const FEED = '/releases/latest/download/latest.json';

/**
 * Why the app would not ask `repository` (OWNER/NAME) for its updates. Empty when it would.
 * @param {string} tauriConf tauri.conf.json
 * @param {string} repository OWNER/NAME, as GitHub names the repository the workflow runs in
 * @param {string} [scripts] the address the release scripts write into latest.json
 */
export function repositoryProblems(tauriConf, repository, scripts = REPOSITORY) {
  const problems = [];
  if (!/^[^/\s]+\/[^/\s]+$/.test(repository)) return [`"${repository}" is not OWNER/NAME`];
  const expected = `https://github.com/${repository}`.toLowerCase();
  const endpoints = JSON.parse(tauriConf).plugins?.updater?.endpoints;
  if (!Array.isArray(endpoints) || endpoints.length === 0) {
    problems.push('tauri.conf.json names no update address (plugins.updater.endpoints)');
  }
  for (const endpoint of Array.isArray(endpoints) ? endpoints : []) {
    if (String(endpoint).toLowerCase() !== `${expected}${FEED}`) {
      problems.push(`the app asks ${endpoint} for updates, this repository is ${repository} (expected https://github.com/${repository}${FEED})`);
    }
  }
  if (scripts.toLowerCase() !== expected) {
    problems.push(`scripts/latest-json.mjs writes addresses below ${scripts}, this repository is ${repository}`);
  }
  return problems;
}

/**
 * Words that say there is no release. From the first release on they are wrong wherever people read them.
 * Between two words any white space counts, also a line break and the ">" of a quoted block, and "%20" (the
 * address of a badge). Whole words only: "no downloads are counted" is not meant.
 */
export const NOT_RELEASED_WORDS = ['nothing is released', 'not released', 'no release exists', 'no download'];
const GAP = '(?:[\\s>]+|%20)';
const NOT_RELEASED = NOT_RELEASED_WORDS.map((words) => new RegExp(`\\b${words.split(' ').join(GAP)}\\b`, 'gi'));

/**
 * The places where `text` says that there is no release, as `{ line, words }`, in the order of the text.
 * @param {string} text the text of a page
 * @param {{ markdown?: boolean }} [how] Markdown: a code span and a fenced code block are left out
 */
export function notReleased(text, { markdown = false } = {}) {
  let read = text;
  if (markdown) {
    const blank = (part) => part.replace(/[^\n]/g, ' ');
    read = read.replace(/^ *(```|~~~)[^\n]*\n[^]*?\n *\1 *$/gm, blank).replace(/`[^`\n]*`/g, blank);
  }
  const found = [];
  for (const pattern of NOT_RELEASED) {
    for (const match of read.matchAll(pattern)) {
      found.push({ at: match.index, line: read.slice(0, match.index).split('\n').length, words: match[0].replace(/[\s>]+/g, ' ') });
    }
  }
  return found.sort((a, b) => a.at - b.at).map(({ line, words }) => ({ line, words }));
}

/** Folders that hold nothing people read in the repository: build output, private notes, other people's code. */
const NOT_PAGES = new Set(['node_modules', 'target', 'dist', 'gen', 'Keys', '_vm']);

/**
 * Every .md and .html file below `root` that goes into the repository, as `{ path, text }` with "/" in the
 * path, sorted. Hidden folders are left out, except .github. CLAUDE.md is private and never committed.
 */
export function publicPages(root) {
  const out = [];
  const walk = (dir) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const path = join(dir, entry.name);
      if (entry.isDirectory()) {
        if (NOT_PAGES.has(entry.name) || (entry.name.startsWith('.') && entry.name !== '.github')) continue;
        walk(path);
      } else if (entry.isFile() && /\.(md|html)$/.test(entry.name) && entry.name !== 'CLAUDE.md') {
        out.push({ path: relative(root, path).split(sep).join('/'), text: readFileSync(path, 'utf8') });
      }
    }
  };
  walk(root);
  return out.sort((a, b) => a.path.localeCompare(b.path));
}

/** Whether about.rs has the About links switched on. */
export const linksPublished = (aboutRs) => /^pub const REPOSITORY_PUBLISHED: bool = true;$/m.test(aboutRs);

/** The version in `[workspace.package]` of the root Cargo.toml, or undefined. */
export function workspaceVersion(cargoToml) {
  const lines = cargoToml.split(/\r?\n/);
  const start = lines.findIndex((l) => l.trim() === '[workspace.package]');
  if (start < 0) return undefined;
  for (const line of lines.slice(start + 1)) {
    if (/^\s*\[/.test(line)) break;
    const m = /^\s*version\s*=\s*"([^"]*)"/.exec(line);
    if (m) return m[1];
  }
  return undefined;
}

/** The version of package `name` in Cargo.lock, or undefined. */
export function lockedVersion(cargoLock, name) {
  const lines = cargoLock.split(/\r?\n/);
  const at = lines.findIndex((l) => l === `name = "${name}"`);
  if (at < 0) return undefined;
  return /^version = "([^"]*)"$/.exec(lines[at + 1] ?? '')?.[1];
}

/**
 * `aboutRs`, `notices` and `pages` are looked at for a tag only: `notices` is the text of the third-party
 * notices, or undefined when the file is not there; `pages` are the pages of the repository (publicPages).
 * @param {{ cargoToml: string, cargoLock: string, packageJson: string, packageLock: string, tauriConf: string, changelog: string, tag?: string, repository?: string, aboutRs?: string, notices?: string, pages?: { path: string, text: string }[] }} input
 * @returns {{ version: string | undefined, problems: string[] }}
 */
export function checkRelease({ cargoToml, cargoLock, packageJson, packageLock, tauriConf, changelog, tag, repository, aboutRs, notices, pages }) {
  const problems = [];
  const version = workspaceVersion(cargoToml);
  if (!version) return { version, problems: ['Cargo.toml has no [workspace.package] version'] };
  if (!VERSION.test(version)) problems.push(`Cargo.toml: ${version} is not an X.Y.Z version`);
  const others = [
    ['desktop/package.json', JSON.parse(packageJson).version],
    ['desktop/package-lock.json', JSON.parse(packageLock).version],
    ['desktop/package-lock.json (packages."")', JSON.parse(packageLock).packages?.['']?.version],
    ['Cargo.lock (spidercleaner)', lockedVersion(cargoLock, 'spidercleaner')],
  ];
  for (const [where, found] of others) {
    if (found !== version) problems.push(`${where} says ${found}, Cargo.toml says ${version}`);
  }
  const own = JSON.parse(tauriConf).version;
  if (own !== undefined && own !== version) problems.push(`tauri.conf.json says ${own}, Cargo.toml says ${version}`);
  if (tag !== undefined) {
    if (tag !== `v${version}`) problems.push(`the tag is ${tag}, the sources are version ${version} (expected tag v${version})`);
    if (!changelogNotes(changelog, version)) problems.push(`CHANGELOG.md has no part "## ${version}" with text`);
    // A released app must be able to show where its help, its source and its updates are, and must carry
    // the notices the licenses of its parts ask for.
    if (!linksPublished(aboutRs ?? '')) {
      problems.push('desktop/src-tauri/src/about.rs still has REPOSITORY_PUBLISHED = false: About would show no links');
    }
    if (!(notices ?? '').startsWith('Third-party notices for SpiderCleaner')) {
      problems.push('desktop/src-tauri/THIRD-PARTY-NOTICES.txt is missing: run scripts/third-party-notices.mjs');
    }
    // What is tagged is what people read once the release is published.
    for (const { path, text } of pages ?? []) {
      for (const { line, words } of notReleased(text, { markdown: path.endsWith('.md') })) {
        problems.push(`${path}:${line} still says "${words}": with this tag a release exists`);
      }
    }
  }
  if (repository !== undefined) problems.push(...repositoryProblems(tauriConf, repository));
  return { version, problems };
}

function main() {
  const args = process.argv.slice(2);
  const opt = {};
  for (let i = 0; i < args.length; i += 2) {
    if (!['--tag', '--root', '--repository'].includes(args[i]) || args[i + 1] === undefined) {
      console.error('usage: release-version.mjs [--tag vX.Y.Z] [--repository OWNER/NAME] [--root DIR]');
      process.exit(2);
    }
    opt[args[i].slice(2)] = args[i + 1];
  }
  const root = opt.root ?? join(dirname(fileURLToPath(import.meta.url)), '..');
  const read = (...p) => readFileSync(join(root, ...p), 'utf8');
  const readIfThere = (...p) => (existsSync(join(root, ...p)) ? read(...p) : undefined);
  const { version, problems } = checkRelease({
    cargoToml: read('Cargo.toml'),
    cargoLock: read('Cargo.lock'),
    packageJson: read('desktop', 'package.json'),
    packageLock: read('desktop', 'package-lock.json'),
    tauriConf: read('desktop', 'src-tauri', 'tauri.conf.json'),
    changelog: read('CHANGELOG.md'),
    tag: opt.tag,
    repository: opt.repository,
    aboutRs: readIfThere('desktop', 'src-tauri', 'src', 'about.rs'),
    notices: readIfThere('desktop', 'src-tauri', 'THIRD-PARTY-NOTICES.txt'),
    pages: opt.tag === undefined ? undefined : publicPages(root),
  });
  if (problems.length) {
    console.error(`::error::This is not ready for a release (${problems[0]})`);
    for (const p of problems) console.error(`  ${p}`);
    process.exit(1);
  }
  console.log(version);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
