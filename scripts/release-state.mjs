#!/usr/bin/env node
// Says what GitHub holds for the release of one tag:
//   node scripts/release-state.mjs TAG
// It prints one word and exits 0:
//   none        there is no release for the tag (or only a draft this token may not see)
//   draft       a draft exists
//   published   a published release exists
// It exits 1 and prints nothing to standard output when GitHub could not be asked: a network error, an
// answer of the server that is no answer to the question, a missing token. "Could not ask" must never
// count as "there is no release": the draft job would then keep a draft of an earlier attempt and make
// a second one for the same tag.
//
// It asks with `gh release view TAG --json isDraft --jq .isDraft`, so GH_TOKEN and GH_REPO must be set
// as for any gh command. gh answers a tag without a release with exit 1 and the one line
// "release not found" (tried with gh 2.106.1 on 2026-12-26). Only that counts as "none".
//
// Two jobs of .github/workflows/release.yml ask: "check", which stops a run whose tag is already
// published before anything is built, and "draft", which replaces a draft and never touches a
// published release.
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

/** What gh writes for a tag that has no release. */
export const NOT_FOUND = 'release not found';

/** The arguments of the question, after `gh`. */
export const question = (tag) => ['release', 'view', tag, '--json', 'isDraft', '--jq', '.isDraft'];

/**
 * Reads the answer of gh.
 * @param {{ status: number | null, stdout?: string, stderr?: string, error?: Error }} answer
 * @returns {'none' | 'draft' | 'published'}
 * Throws when the answer is not one of the three, with what gh said.
 */
export function releaseState({ status, stdout = '', stderr = '', error }) {
  if (error) throw new Error(`gh could not be started: ${error.message}`);
  const out = stdout.trim();
  const lines = stderr
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line !== '');
  if (status === 0 && out === 'true') return 'draft';
  if (status === 0 && out === 'false') return 'published';
  if (status !== 0 && status !== null && out === '' && lines.length === 1 && lines[0] === NOT_FOUND) return 'none';
  const said = [out, ...lines].filter((part) => part !== '').join(' / ') || 'nothing';
  throw new Error(`GitHub could not be asked about the release (gh ended with ${status ?? 'a signal'} and said: ${said})`);
}

/** One line of a log: no line break and no start of a command to the runner. */
const oneLine = (text) => text.replace(/[\r\n\u2028\u2029]+/g, ' ').replace(/::/g, ': :');

function main() {
  const tag = process.argv[2];
  if (tag === undefined || tag === '' || tag.startsWith('-') || process.argv.length !== 3) {
    console.error('usage: release-state.mjs TAG');
    process.exit(2);
  }
  try {
    console.log(releaseState(spawnSync('gh', question(tag), { encoding: 'utf8' })));
  } catch (e) {
    console.error(`::error::${oneLine(e.message)}. Run the job again.`);
    process.exit(1);
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
