#!/usr/bin/env node
// Writes THIRD-PARTY-NOTICES.txt: every package of other people that is part of the app as it is shipped,
// with its license, and the license texts those packages carry.
//   node scripts/third-party-notices.mjs            writes the file
//   node scripts/third-party-notices.mjs --check    exits 1 when the file in the tree is not what would be written
//
// What counts as "part of the app":
// - Rust: every crate the app (`spidercleaner`) links on macOS, Windows or Linux: its normal dependencies and
//   theirs, from `cargo metadata --locked`. Crates that only build (build-dependencies) or only test
//   (dev-dependencies) are not in the shipped program and are left out.
// - npm: the packages under "dependencies" of desktop/package.json and what they need, from
//   desktop/package-lock.json. Build tools (devDependencies) are left out.
//
// It needs the sources of those packages on this computer: `cargo fetch --locked` and `npm ci` in desktop/.
// It reads only. The texts come from the packages' own license files; a package that carries none is listed
// with the license its manifest names. Nothing is fetched from the network by this script itself.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
export const NOTICES = join('desktop', 'src-tauri', 'THIRD-PARTY-NOTICES.txt');
const APP = 'spidercleaner';
/** Said when the check fails: where the steps for a pull request are. A test looks for that part of the page. */
export const CHECK_HELP =
  'In a pull request of Dependabot the file is written again on the branch of the pull request: ' +
  'docs/releasing.md, "A pull request of Dependabot".';
/** The row of the About screen that shows SpiderCleaner's own license, as `desktop/src/text.ts` names it. A test compares them. */
export const ABOUT_LICENSE_ROW = 'Software license';
/** Names of files that hold a license text or a notice, at the top of a package. */
const LICENSE_FILE = /^(licen[cs]e|copying|notice|unlicense|copyright)([-._].*)?$/i;
/** A text longer than this is not a license. */
const MAX_TEXT = 200_000;

const byName = (a, b) => (a.name === b.name ? a.version.localeCompare(b.version) : a.name.localeCompare(b.name));

/** The license files at the top of the folder `dir`, as `{ file, text }`, sorted by name. */
export function licenseTexts(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((name) => LICENSE_FILE.test(name))
    .sort()
    .map((name) => join(dir, name))
    .filter((path) => statSync(path).isFile() && statSync(path).size <= MAX_TEXT)
    .map((path) => ({ file: path, text: clean(readFileSync(path, 'utf8')) }))
    .filter(({ text }) => text.length > 0);
}

/** One form for every text: Unix line ends, no white space at the end of a line or of the text. */
export function clean(text) {
  return text
    .replace(/^\uFEFF/, '')
    .split(/\r?\n/)
    .map((line) => line.replace(/\s+$/, ''))
    .join('\n')
    .trim();
}

/**
 * The crates the app links, from the answer of `cargo metadata`: from the app's package along every
 * dependency that is a normal one (not build, not dev), on any system. Our own crates are left out.
 * @returns {{ name: string, version: string, license: string, repository: string, dir: string }[]}
 */
export function linkedCrates(metadata) {
  const packages = new Map(metadata.packages.map((p) => [p.id, p]));
  const nodes = new Map(metadata.resolve.nodes.map((n) => [n.id, n]));
  const app = metadata.packages.find((p) => p.name === APP && p.source === null);
  if (!app) throw new Error(`cargo metadata does not list the package ${APP}`);
  const seen = new Set([app.id]);
  const queue = [app.id];
  while (queue.length) {
    const node = nodes.get(queue.pop());
    for (const dep of node?.deps ?? []) {
      // `kind: null` is a normal dependency. One edge can be normal for one system and build for another.
      if (!dep.dep_kinds.some((k) => k.kind === null)) continue;
      if (!seen.has(dep.pkg)) {
        seen.add(dep.pkg);
        queue.push(dep.pkg);
      }
    }
  }
  return [...seen]
    .map((id) => packages.get(id))
    // `source: null` is a crate of this repository.
    .filter((p) => p.source !== null)
    .map((p) => ({
      name: p.name,
      version: p.version,
      license: p.license ?? (p.license_file ? `see ${p.license_file}` : 'not named'),
      repository: p.repository ?? '',
      dir: dirname(p.manifest_path),
    }))
    .sort(byName);
}

/**
 * The npm packages the web interface is built from: "dependencies" of the root package and what they need.
 * @param {any} lock package-lock.json (lockfileVersion 3)
 * @returns {{ name: string, version: string, license: string, path: string }[]}
 */
export function runtimePackages(lock) {
  const all = lock.packages ?? {};
  const out = new Map();
  /** The entry `name` resolves to from the package at `from` (a key of `all`), as Node looks it up. */
  const resolve = (from, name) => {
    let base = from;
    for (;;) {
      const key = `${base ? `${base}/` : ''}node_modules/${name}`;
      if (all[key]) return key;
      if (!base) return undefined;
      const at = base.lastIndexOf('node_modules/');
      base = at <= 0 ? '' : base.slice(0, at - 1);
    }
  };
  const walk = (from, names) => {
    for (const name of names) {
      const key = resolve(from, name);
      if (!key || out.has(key)) continue;
      const entry = all[key];
      // A package that is only there for building is not walked into from a runtime package.
      out.set(key, { name, version: entry.version, license: entry.license ?? 'not named', path: key });
      walk(key, Object.keys({ ...entry.dependencies, ...entry.optionalDependencies, ...entry.peerDependencies }));
    }
  };
  walk('', Object.keys(all['']?.dependencies ?? {}));
  return [...out.values()].sort(byName);
}

/**
 * The width the file is written for: the app shows it in a block of that width. A longer line is broken at
 * its spaces. Only a single word that is longer (an address in a license text) stays on one line.
 */
export const WIDTH = 100;

/** What the file says about its own lines. It must stay true: a test reads the file against it. */
export const LINES_NOTE =
  `A line of a license text that was longer than ${WIDTH} characters was broken at a space, and its words are ` +
  'unchanged. Only a single word that is longer than that, such as an address, stays on one line.';

/**
 * Breaks a line that is longer than WIDTH at its spaces. The words and their order stay as they are. The
 * following lines get `indent`. A single word that is longer than the width (an address) stays whole.
 */
export function wrap(line, indent) {
  if (line.length <= WIDTH) return [line];
  const lead = line.match(/^\s*/)[0];
  const next = indent ?? lead;
  const out = [];
  let current = '';
  for (const word of line.slice(lead.length).split(/ +/)) {
    const start = out.length ? next : lead;
    if (current === '') current = start + word;
    else if (current.length + 1 + word.length > WIDTH) {
      out.push(current);
      current = next + word;
    } else current += ` ${word}`;
  }
  out.push(current);
  return out;
}

/** `Carried by: a 1.0.0, b 2.0.0, ...` in lines of at most WIDTH, broken only between two packages. */
export function carriedBy(users) {
  const out = [];
  let current = 'Carried by:';
  users.forEach((user, i) => {
    const item = user + (i < users.length - 1 ? ',' : '');
    if (current.length + 1 + item.length > WIDTH && current.trim() !== '') {
      out.push(current);
      current = `    ${item}`;
    } else current += ` ${item}`;
  });
  out.push(current);
  return out;
}

/**
 * The whole file as text.
 * @param {{ crates: {name:string,version:string,license:string,repository:string,texts:string[]}[], npm: {name:string,version:string,license:string,texts:string[]}[] }} input
 */
export function render({ crates, npm }) {
  const lines = [
    'Third-party notices for SpiderCleaner',
    '',
    ...wrap(
      'SpiderCleaner is built from the work of other people. This file lists every package of theirs that is ' +
        'part of the app as it is shipped, with the license it is under, and then the license texts those ' +
        `packages carry. SpiderCleaner itself is under the MIT License (see "${ABOUT_LICENSE_ROW}" in About).`,
    ),
    '',
    ...wrap(
      `Written by scripts/third-party-notices.mjs from Cargo.lock and desktop/package-lock.json. Do not edit. ${LINES_NOTE}`,
    ),
    '',
    `Rust crates (${crates.length})`,
    '',
  ];
  /** text -> the packages that carry it */
  const texts = new Map();
  const note = (label, text) => texts.set(text, [...(texts.get(text) ?? []), label]);
  for (const c of crates) {
    // The address on a line of its own: together they are longer than a line of the block the app shows.
    lines.push(`${c.name} ${c.version}  [${c.license}]`);
    if (c.repository) lines.push(`    ${c.repository}`);
    c.texts.forEach((text) => note(`${c.name} ${c.version}`, text));
  }
  lines.push('', `npm packages in the interface (${npm.length})`, '');
  for (const p of npm) {
    lines.push(`${p.name} ${p.version}  [${p.license}]`);
    p.texts.forEach((text) => note(`${p.name} ${p.version}`, text));
  }
  const without = [...crates, ...npm].filter((p) => p.texts.length === 0).map((p) => `${p.name} ${p.version}`);
  if (without.length) {
    lines.push('', ...wrap('These packages carry no license file of their own. The license their manifest names is above:'), '');
    lines.push(...without);
  }
  lines.push('', '', 'License texts', '');
  // The text that the most packages share comes first; ties by the text's hash, so the order never moves.
  const hash = (text) => createHash('sha256').update(text).digest('hex');
  const ordered = [...texts.entries()].sort(
    (a, b) => b[1].length - a[1].length || hash(a[0]).localeCompare(hash(b[0])),
  );
  for (const [text, users] of ordered) {
    lines.push('='.repeat(WIDTH), ...carriedBy(users), '-'.repeat(WIDTH), '');
    lines.push(...text.split('\n').flatMap((line) => wrap(line)), '');
  }
  return `${lines.join('\n').trimEnd()}\n`;
}

function build() {
  const metadata = JSON.parse(
    execFileSync('cargo', ['metadata', '--format-version', '1', '--locked'], {
      cwd: ROOT,
      encoding: 'utf8',
      maxBuffer: 256 * 1024 * 1024,
    }),
  );
  const crates = linkedCrates(metadata).map((c) => ({ ...c, texts: licenseTexts(c.dir).map((t) => t.text) }));
  const lock = JSON.parse(readFileSync(join(ROOT, 'desktop', 'package-lock.json'), 'utf8'));
  const npm = runtimePackages(lock).map((p) => {
    const dir = join(ROOT, 'desktop', p.path);
    if (!existsSync(dir)) throw new Error(`${p.path} is not installed: run "npm ci" in desktop/ first`);
    return { ...p, texts: licenseTexts(dir).map((t) => t.text) };
  });
  return render({ crates, npm });
}

function main() {
  const args = process.argv.slice(2);
  if (args.length > 1 || (args.length === 1 && args[0] !== '--check')) {
    console.error('usage: third-party-notices.mjs [--check]');
    process.exit(2);
  }
  const text = build();
  const file = join(ROOT, NOTICES);
  if (args[0] === '--check') {
    const have = existsSync(file) ? readFileSync(file, 'utf8') : undefined;
    if (have !== text) {
      console.error(
        `::error::${NOTICES} is ${have === undefined ? 'missing' : 'out of date'}. Run "node scripts/third-party-notices.mjs" and commit the file.`,
      );
      console.error(`  ${CHECK_HELP}`);
      process.exit(1);
    }
    console.log(`${NOTICES} is up to date`);
    return;
  }
  writeFileSync(file, text);
  console.log(`wrote ${NOTICES} (${text.length} characters)`);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
