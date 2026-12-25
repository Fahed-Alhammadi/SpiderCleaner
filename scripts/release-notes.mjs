#!/usr/bin/env node
// Writes the text of a release on GitHub:
//   node scripts/release-notes.mjs --version X.Y.Z [--changelog CHANGELOG.md] [--out FILE]
// First a short part that says which file is for which system: the release page lists seven files, and
// two of them are for the app's updater only. Then the part of CHANGELOG.md for the version.
// Without --out the text goes to standard output. It exits 1 when the changelog has no part for the
// version.
//
// The changelog is wrapped at about 100 characters, and GitHub shows every line break of a release text
// as a break. So the wrapped lines of a paragraph and of a list item are joined into one line here
// (joinWrappedLines). Only line breaks change: every word stays, in its order. Nothing is joined across
// an empty line, a list item, a heading, a table, a quote or a code block.
//
// This text is for the release page only. The notes in latest.json (scripts/latest-json.mjs) and the
// "What's new" of the app, which reads the changelog it was built with, are not made from it.
import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { changelogNotes, VERSION } from './latest-json.mjs';

/** The seven files of a release, as the draft job of .github/workflows/release.yml checks them. */
export function releaseFiles(version) {
  const name = `SpiderCleaner_${version}_`;
  return {
    dmg: `${name}universal.dmg`,
    exe: `${name}x64-setup.exe`,
    deb: `${name}amd64.deb`,
    appImage: `${name}amd64.AppImage`,
    sums: 'SHA256SUMS.txt',
    latest: 'latest.json',
    app: `${name}universal.app.tar.gz`,
  };
}

/** The systems, in the words of the table in README.md ("Quick start"). A test holds them to it. */
export const SYSTEMS = {
  macos: 'macOS 15 or later, Apple silicon and Intel',
  windows: 'Windows 11, 64-bit',
  linux: 'Ubuntu 26.04 and 24.04, Debian 13, 64-bit',
};

/** The part "Which file is for which system". */
export function whichFile(version) {
  const f = releaseFiles(version);
  return [
    '### Which file is for which system',
    '',
    `- **${SYSTEMS.macos}:** \`${f.dmg}\``,
    `- **${SYSTEMS.windows}:** \`${f.exe}\`. The installer is not code signed, so Windows shows a SmartScreen warning on a first install. Choose "More info", then "Run anyway".`,
    `- **${SYSTEMS.linux}:** \`${f.deb}\`. To run it without installing: \`${f.appImage}\`.`,
    `- \`${f.sums}\` holds the SHA-256 checksum of every other file, to check a download.`,
    `- \`${f.latest}\` and \`${f.app}\` are for the app's own updater. You do not need to download them.`,
  ].join('\n');
}

const FENCE = /^(`{3,}|~{3,})/;
const LIST_ITEM = /^(?:[-*+]|\d{1,9}[.)])(?:\s+|$)/;
const THEMATIC = /^([-*_])(?:\s*\1){2,}\s*$/;
const HARD_BREAK = /(?: {2,}|\\)$/;

/** A line that is a block of its own, or part of one this script does not look into. */
const standsAlone = (text) =>
  /^#{1,6}(?:\s|$)/.test(text) || // a heading
  text.startsWith('>') || // a quote
  text.startsWith('<') || // HTML
  text.includes('|') || // a table row
  THEMATIC.test(text) ||
  /^(?:=+|-+)\s*$/.test(text) || // the line below a heading of the other form
  /^\[[^\]]+\]:\s/.test(text); // the target of a link

/**
 * Joins the wrapped lines of every paragraph and every list item into one line.
 * Only a line break with the indent after it becomes one space, so every word stays. A line is joined to
 * the one before only when both are running text. When in doubt a line break stays: that shows as a break
 * on GitHub, as it did before, and changes no meaning.
 * @param {string} markdown
 * @returns {string}
 */
export function joinWrappedLines(markdown) {
  const out = [];
  let open = false; // the last line of `out` is running text that the next line may continue
  let fence = null; // inside a code block between fences: the character of its fence
  let inList = false;
  let contentIndent = 0; // where the text of the last list item starts
  let afterBlank = true;
  let code = false; // the line before was a line of an indented code block
  for (const raw of markdown.split(/\r?\n/)) {
    const text = raw.trim();
    if (fence !== null) {
      out.push(raw);
      if (FENCE.test(text) && text[0] === fence && /^(`+|~+)$/.test(text)) fence = null;
      continue;
    }
    if (text === '') {
      out.push('');
      open = false;
      afterBlank = true;
      continue;
    }
    const indent = raw.length - raw.trimStart().length;
    if (FENCE.test(text)) {
      fence = text[0];
      out.push(raw);
      open = false;
      code = false;
    } else if ((afterBlank || code) && indent >= (inList ? contentIndent : 0) + 4) {
      // An indented code block: as it is.
      out.push(raw);
      open = false;
      code = true;
    } else if (standsAlone(text)) {
      if (indent === 0) inList = false;
      out.push(raw);
      open = false;
      code = false;
    } else if (LIST_ITEM.test(text)) {
      inList = true;
      contentIndent = indent + LIST_ITEM.exec(text)[0].length;
      out.push(raw);
      open = !HARD_BREAK.test(raw);
      code = false;
    } else {
      // Running text: the next line of a paragraph or of a list item, or the first line of a paragraph.
      if (afterBlank && indent === 0) inList = false;
      if (open) out[out.length - 1] = `${out[out.length - 1].trimEnd()} ${raw.trimStart()}`;
      else out.push(raw);
      open = !HARD_BREAK.test(raw);
      code = false;
    }
    afterBlank = false;
  }
  return out.map((line) => (HARD_BREAK.test(line) ? line : line.trimEnd())).join('\n');
}

/**
 * The whole text of the release, or undefined when the changelog has no part for the version.
 * @param {{ version: string, changelog: string }} input
 */
export function releaseNotes({ version, changelog }) {
  if (!VERSION.test(version)) throw new Error(`Not a release version: ${version}`);
  const entry = changelogNotes(changelog, version);
  if (entry === undefined) return undefined;
  return `${whichFile(version)}\n\n### What is in this version\n\n${joinWrappedLines(entry)}\n`;
}

const USAGE = 'usage: release-notes.mjs --version X.Y.Z [--changelog CHANGELOG.md] [--out FILE]';

function main() {
  const args = process.argv.slice(2);
  const opt = { changelog: 'CHANGELOG.md' };
  for (let i = 0; i < args.length; i += 2) {
    const [name, value] = [args[i], args[i + 1]];
    if (!['--version', '--changelog', '--out'].includes(name) || value === undefined) {
      console.error(USAGE);
      process.exit(2);
    }
    opt[name.slice(2)] = value;
  }
  if (!opt.version) {
    console.error(USAGE);
    process.exit(2);
  }
  let notes;
  try {
    notes = releaseNotes({ version: opt.version, changelog: readFileSync(opt.changelog, 'utf8') });
  } catch (e) {
    console.error(`::error::${String(e.message).split('\n')[0]}`);
    process.exit(1);
  }
  if (notes === undefined) {
    console.error(`::error::${opt.changelog} has no part for version ${opt.version}`);
    process.exit(1);
  }
  if (opt.out) writeFileSync(opt.out, notes);
  else process.stdout.write(notes);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
