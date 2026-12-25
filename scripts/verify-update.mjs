#!/usr/bin/env node
// Checks latest.json and the packages it names the way the app's updater will, before a release is shown
// to anybody:
//   node scripts/verify-update.mjs --dir DIR --latest FILE --version X.Y.Z [--config tauri.conf.json]
// For every platform key the updater can ask for:
//   - the key is there, and no key is there that this project does not build,
//   - the address is the one of this version on the project's release page, and the file is in DIR,
//   - the signature is a valid minisign signature of that file by the public key in
//     desktop/src-tauri/tauri.conf.json (plugins.updater.pubkey), the key every installed app trusts,
//   - the version inside the signature is the announced version (the app has requireSignedVersion on,
//     so a signature without it, or with another one, is refused by the app).
// Exits 1 and names every problem when one check fails. It reads no private key.
//
// The signature check is written out here with node:crypto and follows tauri-plugin-updater 2.14.1
// (`verify_signature`, minisign-verify): Ed25519 over the BLAKE2b-512 digest of the file ("ED"), or over
// the file itself ("Ed", the old form), then a second Ed25519 signature over the first signature and the
// trusted comment.
import { createHash, createPublicKey, verify } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { BASE_URL, VERSION, packages } from './latest-json.mjs';

const CONFIG = join(dirname(fileURLToPath(import.meta.url)), '..', 'desktop', 'src-tauri', 'tauri.conf.json');

// The fixed start of an Ed25519 public key in SubjectPublicKeyInfo form (RFC 8410).
const SPKI_ED25519 = Buffer.from('302a300506032b6570032100', 'hex');

const ed25519 = (raw) => createPublicKey({ key: Buffer.concat([SPKI_ED25519, raw]), format: 'der', type: 'spki' });

/** Strict base64: Node's decoder skips what it does not know, so the text is compared after a round trip. */
function base64(text, what) {
  const bytes = Buffer.from(text, 'base64');
  if (!text || bytes.toString('base64') !== text) throw new Error(`${what} is not base64`);
  return bytes;
}

/** The public key in Tauri's form (base64 of a minisign public key file) as `{ keyId, key }`. */
export function decodePublicKey(tauriPublicKey) {
  const lines = base64(String(tauriPublicKey).trim(), 'the public key').toString('utf8').split('\n');
  if (!lines[0].startsWith('untrusted comment: ')) throw new Error('the public key has no comment line');
  const bytes = base64((lines[1] ?? '').trim(), 'the public key line');
  if (bytes.length !== 42 || bytes.subarray(0, 2).toString('latin1') !== 'Ed') throw new Error('not a minisign public key');
  return { keyId: bytes.subarray(2, 10), key: bytes.subarray(10) };
}

/**
 * Checks `signature` (the content of a `.sig` file from `tauri signer sign`, as latest.json carries it)
 * over `data` with `tauriPublicKey`. Returns the trusted comment and the version it names. Throws when
 * anything does not fit. The trusted comment is read only after both signatures were checked.
 */
export function verifyUpdateSignature(data, signature, tauriPublicKey) {
  const publicKey = decodePublicKey(tauriPublicKey);
  const lines = base64(String(signature).trim(), 'the signature').toString('utf8').split('\n');
  if (lines.length < 4) throw new Error('the signature has fewer than four lines');
  if (!lines[0].startsWith('untrusted comment: ')) throw new Error('the signature has no comment line');
  const sig = base64(lines[1].trim(), 'the signature line');
  if (sig.length !== 74) throw new Error('the signature line has the wrong length');
  const algorithm = sig.subarray(0, 2).toString('latin1');
  if (algorithm !== 'ED' && algorithm !== 'Ed') throw new Error(`unknown signature algorithm ${JSON.stringify(algorithm)}`);
  if (!sig.subarray(2, 10).equals(publicKey.keyId)) throw new Error('the signature was made with another key');
  const prefix = 'trusted comment: ';
  if (!lines[2].startsWith(prefix)) throw new Error('the signature has no trusted comment');
  const trustedComment = lines[2].slice(prefix.length).replace(/\r$/, '');
  const globalSig = base64(lines[3].trim(), 'the global signature line');
  if (globalSig.length !== 64) throw new Error('the global signature has the wrong length');

  const key = ed25519(publicKey.key);
  const message = algorithm === 'ED' ? createHash('blake2b512').update(data).digest() : data;
  if (!verify(null, message, key, sig.subarray(10))) throw new Error('the signature does not fit the file');
  if (!verify(null, Buffer.concat([sig.subarray(10), Buffer.from(trustedComment, 'utf8')]), key, globalSig)) {
    throw new Error('the trusted comment was changed after signing');
  }
  const field = trustedComment.split('\t').find((f) => f.startsWith('version:'));
  return { trustedComment, version: field?.slice('version:'.length) };
}

/**
 * @param {{ manifest: any, version: string, publicKey: string, files: string[], read: (name: string) => Buffer }} input
 * Returns the list of problems. Empty means the app's updater will accept every package.
 */
export function checkLatestJson({ manifest, version, publicKey, files, read }) {
  const problems = [];
  if (!VERSION.test(version)) return [`Not a release version: ${version}`];
  if (manifest?.version !== version) problems.push(`latest.json says version ${manifest?.version}, expected ${version}`);
  if (typeof manifest?.notes !== 'string' || !manifest.notes) problems.push('latest.json has no notes');
  if (Number.isNaN(Date.parse(manifest?.pub_date))) problems.push('latest.json has no valid pub_date');
  const platforms = manifest?.platforms ?? {};
  const wanted = new Map(packages(version).flatMap((p) => p.keys.map((k) => [k, p])));
  for (const key of Object.keys(platforms)) {
    if (!wanted.has(key)) problems.push(`${key}: a key this project does not build`);
  }
  const checked = new Map();
  for (const [key, { pattern }] of wanted) {
    const entry = platforms[key];
    if (!entry) {
      problems.push(`${key}: missing`);
      continue;
    }
    const start = `${BASE_URL}/v${version}/`;
    if (typeof entry.url !== 'string' || !entry.url.startsWith(start)) {
      problems.push(`${key}: the address is not below ${start}`);
      continue;
    }
    let name;
    try {
      name = decodeURIComponent(entry.url.slice(start.length));
    } catch {
      name = '';
    }
    if (!pattern.test(name)) {
      problems.push(`${key}: ${entry.url} is not the package for this key`);
      continue;
    }
    if (!files.includes(name)) {
      problems.push(`${key}: ${name} is not in the folder`);
      continue;
    }
    const id = `${name}\n${entry.signature}`;
    if (!checked.has(id)) {
      try {
        const signed = verifyUpdateSignature(read(name), entry.signature, publicKey);
        if (signed.version === undefined) checked.set(id, 'the signature names no version (the app asks for one)');
        else if (signed.version !== version) checked.set(id, `the signature is for version ${signed.version}`);
        else checked.set(id, null);
      } catch (e) {
        checked.set(id, e.message);
      }
    }
    if (checked.get(id)) problems.push(`${key}: ${name}: ${checked.get(id)}`);
  }
  return problems;
}

const USAGE = 'usage: verify-update.mjs --dir DIR --latest FILE --version X.Y.Z [--config tauri.conf.json]';

async function main() {
  const { readdirSync } = await import('node:fs');
  const args = process.argv.slice(2);
  const opt = {};
  for (let i = 0; i < args.length; i += 2) {
    const [name, value] = [args[i], args[i + 1]];
    if (!['--dir', '--latest', '--version', '--config'].includes(name) || value === undefined) {
      console.error(USAGE);
      process.exit(2);
    }
    opt[name.slice(2)] = value;
  }
  if (!opt.dir || !opt.latest || !opt.version) {
    console.error(USAGE);
    process.exit(2);
  }
  const publicKey = JSON.parse(readFileSync(opt.config ?? CONFIG, 'utf8'))?.plugins?.updater?.pubkey;
  let problems;
  try {
    problems = checkLatestJson({
      manifest: JSON.parse(readFileSync(opt.latest, 'utf8')),
      version: opt.version,
      publicKey,
      files: readdirSync(opt.dir),
      read: (name) => readFileSync(join(opt.dir, name)),
    });
  } catch (e) {
    problems = [e.message];
  }
  if (problems.length) {
    console.error(`::error::latest.json would be refused by the app (${problems.length} problem${problems.length > 1 ? 's' : ''})`);
    for (const p of problems) console.error(`  ${p}`);
    process.exit(1);
  }
  console.log(`latest.json ${opt.version}: every package is signed by the key in the app, for this version.`);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) await main();
