// @vitest-environment node
// The scripts of the release workflow: scripts/latest-json.mjs (the update list), scripts/verify-update.mjs
// (the check the app's updater will do, done before a release is shown) and scripts/release-version.mjs
// (tag, Cargo.toml and package.json must agree). Signatures are made here with a throwaway key.
import { createHash, generateKeyPairSync, randomBytes, sign, type KeyObject } from 'node:crypto'
import { execFileSync, spawnSync } from 'node:child_process'
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, relative, sep } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { afterAll, describe, expect, it } from 'vitest'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..')
const script = (name: string) => pathToFileURL(join(ROOT, 'scripts', name)).href

type Manifest = { version: string; notes: string; pub_date: string; platforms: Record<string, { signature: string; url: string }> }
type LatestJson = {
  BASE_URL: string
  platformKeys(): string[]
  changelogNotes(changelog: string, version: string): string | undefined
  buildLatestJson(input: { files: string[]; readSig: (name: string) => string; version: string; notes?: string; pubDate: Date }): Manifest
  packages(version: string): { kind: string; pattern: RegExp; keys: string[] }[]
}
type Answered = { status: number | null; stdout?: string; stderr?: string; error?: Error }
type ReleaseState = {
  NOT_FOUND: string
  question(tag: string): string[]
  releaseState(answer: Answered): 'none' | 'draft' | 'published'
}
type ReleaseNotes = {
  SYSTEMS: Record<'macos' | 'windows' | 'linux', string>
  releaseFiles(version: string): Record<'dmg' | 'exe' | 'deb' | 'appImage' | 'sums' | 'latest' | 'app', string>
  whichFile(version: string): string
  joinWrappedLines(markdown: string): string
  releaseNotes(input: { version: string; changelog: string }): string | undefined
}
type VerifyUpdate = {
  verifyUpdateSignature(data: Buffer, signature: string, publicKey: string): { trustedComment: string; version?: string }
  checkLatestJson(input: { manifest: unknown; version: string; publicKey: string; files: string[]; read: (name: string) => Buffer }): string[]
}
type ReleaseVersion = {
  workspaceVersion(cargoToml: string): string | undefined
  lockedVersion(cargoLock: string, name: string): string | undefined
  checkRelease(input: { [key: string]: string | undefined | { path: string; text: string }[] }): { version?: string; problems: string[] }
  repositoryProblems(tauriConf: string, repository: string, scripts?: string): string[]
  linksPublished(aboutRs: string): boolean
  NOT_RELEASED_WORDS: string[]
  notReleased(text: string, how?: { markdown?: boolean }): { line: number; words: string }[]
  publicPages(root: string): { path: string; text: string }[]
}
type Notices = {
  NOTICES: string
  WIDTH: number
  LINES_NOTE: string
  CHECK_HELP: string
  ABOUT_LICENSE_ROW: string
  wrap(line: string, indent?: string): string[]
  clean(text: string): string
  linkedCrates(metadata: unknown): { name: string; version: string; license: string; repository: string; dir: string }[]
  runtimePackages(lock: unknown): { name: string; version: string; license: string; path: string }[]
  render(input: { crates: unknown[]; npm: unknown[] }): string
}
type FullRun = {
  FULL_RUN_JOBS: [number, string][]
  parseJobs(text: string): { conclusion: string; name: string }[]
  fullRunProblems(text: string): string[]
}
type Answer = { code: boolean; reason: string; base?: string }
type PullRequestRun = { databaseId: number; headSha: string; number: number }
type Changes = {
  BUILT_IN: string[]
  isText(path: string): boolean
  classify(paths: string[]): Answer
  printable(text: string): string
  decide(input: {
    event: string
    runs: () => { databaseId: number; headSha: string; event: string }[]
    distance: (sha: string) => number | undefined
    jobsOf: (run: number) => string
    changed: (base: string) => string[]
    proven?: () => PullRequestRun | undefined
    maxChecks?: number
  }): Answer
  provenByPullRequest(input: { git: (...args: string[]) => string; runs: () => PullRequestRun[]; jobsOf: (run: number) => string; runNumber: number }): PullRequestRun | undefined
}
const fullRun = async () => (await import(script('ci-full-run.mjs'))) as FullRun
const changes = async () => (await import(script('ci-changes.mjs'))) as Changes
const notices = async () => (await import(script('third-party-notices.mjs'))) as Notices
const latestJson = async () => (await import(script('latest-json.mjs'))) as LatestJson
const verifyUpdate = async () => (await import(script('verify-update.mjs'))) as VerifyUpdate
const releaseVersion = async () => (await import(script('release-version.mjs'))) as ReleaseVersion
const releaseState = async () => (await import(script('release-state.mjs'))) as ReleaseState
const releaseNotes = async () => (await import(script('release-notes.mjs'))) as ReleaseNotes

const b64 = (text: string) => Buffer.from(text).toString('base64')

/** A throwaway minisign key in Tauri's form, and a signer that writes what `tauri signer sign` writes. */
function throwawayKey() {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519')
  const pk = Buffer.from(publicKey.export({ format: 'jwk' }).x!, 'base64url')
  const keyId = randomBytes(8)
  const tauriPublicKey = b64(`untrusted comment: minisign public key: TEST\n${Buffer.concat([Buffer.from('Ed'), keyId, pk]).toString('base64')}\n`)
  return { privateKey, keyId, tauriPublicKey }
}

function signFile(
  key: { privateKey: KeyObject; keyId: Buffer },
  data: Buffer,
  trustedComment: string,
  { legacy = false, tamperComment }: { legacy?: boolean; tamperComment?: string } = {},
) {
  const sig = sign(null, legacy ? data : createHash('blake2b512').update(data).digest(), key.privateKey)
  const global = sign(null, Buffer.concat([sig, Buffer.from(trustedComment)]), key.privateKey)
  const line = Buffer.concat([Buffer.from(legacy ? 'Ed' : 'ED'), key.keyId, sig]).toString('base64')
  return b64(
    `untrusted comment: signature from tauri secret key\n${line}\ntrusted comment: ${tamperComment ?? trustedComment}\n${global.toString('base64')}\n`,
  )
}

const V = '0.1.0'
const NAMES = [
  `SpiderCleaner_${V}_x64-setup.exe`,
  `SpiderCleaner_${V}_amd64.AppImage`,
  `SpiderCleaner_${V}_amd64.deb`,
  `SpiderCleaner_${V}_universal.app.tar.gz`,
]
const KEYS = [
  'windows-x86_64',
  'windows-x86_64-nsis',
  'linux-x86_64',
  'linux-x86_64-appimage',
  'linux-x86_64-deb',
  'darwin-aarch64',
  'darwin-x86_64',
  'darwin-aarch64-app',
  'darwin-x86_64-app',
]

/** A release folder in memory: four packages, signed for `signedVersion` by `key`. */
function release(key: ReturnType<typeof throwawayKey>, signedVersion: string | null = V) {
  const content = new Map<string, Buffer>()
  for (const name of NAMES) {
    const data = randomBytes(300)
    content.set(name, data)
    const comment = `timestamp:1798100000\tfile:${name}${signedVersion === null ? '' : `\tversion:${signedVersion}`}`
    content.set(`${name}.sig`, Buffer.from(signFile(key, data, comment)))
  }
  return content
}

async function manifestOf(content: Map<string, Buffer>, version = V) {
  const { buildLatestJson } = await latestJson()
  return buildLatestJson({
    files: [...content.keys()],
    readSig: (name) => content.get(name)!.toString('utf8'),
    version,
    notes: 'Notes.',
    pubDate: new Date('2026-12-25T10:00:00.123Z'),
  })
}

describe('latest-json', () => {
  it('writes every key the updater can ask for, each with its own package', async () => {
    const { platformKeys, BASE_URL } = await latestJson()
    const content = release(throwawayKey())
    const manifest = await manifestOf(content)
    expect(platformKeys().sort()).toEqual([...KEYS].sort())
    expect(Object.keys(manifest.platforms).sort()).toEqual([...KEYS].sort())
    expect(manifest.version).toBe(V)
    expect(manifest.pub_date).toBe('2026-12-25T10:00:00Z')
    const file = (key: string) => manifest.platforms[key]!.url.replace(`${BASE_URL}/v${V}/`, '')
    expect(file('windows-x86_64')).toBe(NAMES[0])
    expect(file('windows-x86_64-nsis')).toBe(NAMES[0])
    // The plain Linux key is the AppImage. A .deb install asks for its own key first and gets the .deb.
    expect(file('linux-x86_64')).toBe(NAMES[1])
    expect(file('linux-x86_64-appimage')).toBe(NAMES[1])
    expect(file('linux-x86_64-deb')).toBe(NAMES[2])
    for (const key of KEYS.filter((k) => k.startsWith('darwin'))) expect(file(key)).toBe(NAMES[3])
    expect(BASE_URL).toBe('https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/download')
    for (const { url } of Object.values(manifest.platforms)) expect(url).not.toContain('api.github.com')
  })

  it('writes nothing when a package or a signature is missing, doubled or empty', async () => {
    const key = throwawayKey()
    for (const name of NAMES) {
      const noPackage = release(key)
      noPackage.delete(name)
      await expect(manifestOf(noPackage)).rejects.toThrow(/latest\.json not written/)
      const noSig = release(key)
      noSig.delete(`${name}.sig`)
      await expect(manifestOf(noSig)).rejects.toThrow(/no updater signature/)
      const emptySig = release(key)
      emptySig.set(`${name}.sig`, Buffer.from(' \n'))
      await expect(manifestOf(emptySig)).rejects.toThrow(/is empty/)
    }
    // Packages of another version do not count.
    await expect(manifestOf(release(key), '0.1.1')).rejects.toThrow(/latest\.json not written/)
    await expect(manifestOf(release(key), 'v0.1.0')).rejects.toThrow(/Not a release version/)
  })

  it('takes the notes of one version out of the changelog', async () => {
    const { changelogNotes } = await latestJson()
    const changelog = '# Changelog\n\n## Unreleased\n\n## 0.1.1 (2027-01-10)\n\n**Second.**\n\n## 0.1.0 (2026-12-30)\n\n**First.**\n\n- One\n'
    expect(changelogNotes(changelog, '0.1.0')).toBe('**First.**\n\n- One')
    expect(changelogNotes(changelog, '0.1.1')).toBe('**Second.**')
    expect(changelogNotes(changelog, '0.1')).toBeUndefined()
    expect(changelogNotes(changelog, '0.2.0')).toBeUndefined()
  })
})

describe('verify-update', () => {
  it('accepts a file signed by the key, in both forms of minisign, and says which version was signed', async () => {
    const { verifyUpdateSignature } = await verifyUpdate()
    const key = throwawayKey()
    const data = randomBytes(5000)
    const comment = 'timestamp:1798100000\tfile:a.deb\tversion:0.1.0'
    expect(verifyUpdateSignature(data, signFile(key, data, comment), key.tauriPublicKey)).toEqual({ trustedComment: comment, version: '0.1.0' })
    expect(verifyUpdateSignature(data, signFile(key, data, comment, { legacy: true }), key.tauriPublicKey).version).toBe('0.1.0')
    expect(verifyUpdateSignature(data, signFile(key, data, 'timestamp:1\tfile:a.deb'), key.tauriPublicKey).version).toBeUndefined()
  })

  it('refuses a changed file, another key, a changed comment and a broken signature', async () => {
    const { verifyUpdateSignature } = await verifyUpdate()
    const key = throwawayKey()
    const data = randomBytes(5000)
    const comment = 'timestamp:1798100000\tfile:a.deb\tversion:0.1.0'
    const good = signFile(key, data, comment)

    const changed = Buffer.from(data)
    changed[100]! ^= 1
    expect(() => verifyUpdateSignature(changed, good, key.tauriPublicKey)).toThrow(/does not fit the file/)

    // Another key with another id, and another key that claims the same id.
    expect(() => verifyUpdateSignature(data, good, throwawayKey().tauriPublicKey)).toThrow(/another key/)
    const sameId = { ...throwawayKey(), keyId: key.keyId }
    expect(() => verifyUpdateSignature(data, signFile(sameId, data, comment), key.tauriPublicKey)).toThrow(/does not fit the file/)

    // The version in the comment is covered by the second signature.
    const forged = signFile(key, data, comment, { tamperComment: comment.replace('0.1.0', '9.9.9') })
    expect(() => verifyUpdateSignature(data, forged, key.tauriPublicKey)).toThrow(/trusted comment was changed/)

    expect(() => verifyUpdateSignature(data, 'not base64 !', key.tauriPublicKey)).toThrow(/not base64/)
    expect(() => verifyUpdateSignature(data, b64('untrusted comment: x\nAAAA\n'), key.tauriPublicKey)).toThrow()
    expect(() => verifyUpdateSignature(data, good, 'AAAA')).toThrow()
  })

  it('passes a complete release and names what is wrong with a bad one', async () => {
    const { checkLatestJson } = await verifyUpdate()
    const key = throwawayKey()
    const content = release(key)
    const manifest = await manifestOf(content)
    const check = (m: unknown, c = content, publicKey = key.tauriPublicKey, version = V) =>
      checkLatestJson({ manifest: m, version, publicKey, files: [...c.keys()], read: (name) => c.get(name)! })
    expect(check(manifest)).toEqual([])

    // The key that is in the app is not the one that signed: every key fails.
    expect(check(manifest, content, throwawayKey().tauriPublicKey)).toHaveLength(KEYS.length)

    // A package that was changed after signing.
    const swapped = new Map(content)
    swapped.set(NAMES[2]!, randomBytes(300))
    expect(check(manifest, swapped)).toEqual([`linux-x86_64-deb: ${NAMES[2]}: the signature does not fit the file`])

    // Signed for another version, or for none: the app has requireSignedVersion on.
    const other = release(key, '0.0.9')
    expect(check(await manifestOf(other), other).every((p) => p.includes('the signature is for version 0.0.9'))).toBe(true)
    expect(check(await manifestOf(other), other)).toHaveLength(KEYS.length)
    const none = release(key, null)
    expect(check(await manifestOf(none), none).every((p) => p.includes('names no version'))).toBe(true)

    const clone = () => structuredClone(manifest)
    const missing = clone()
    delete missing.platforms['darwin-x86_64']
    expect(check(missing)).toEqual(['darwin-x86_64: missing'])
    const extra = clone()
    extra.platforms['windows-aarch64'] = extra.platforms['windows-x86_64']!
    expect(check(extra)).toEqual(['windows-aarch64: a key this project does not build'])
    const elsewhere = clone()
    elsewhere.platforms['linux-x86_64']!.url = `https://example.com/${NAMES[1]}`
    expect(check(elsewhere)[0]).toMatch(/^linux-x86_64: the address is not below /)
    // The .deb key must never hand out the AppImage: dpkg could not install it.
    const crossed = clone()
    crossed.platforms['linux-x86_64-deb'] = crossed.platforms['linux-x86_64']!
    expect(check(crossed)[0]).toMatch(/^linux-x86_64-deb: .* is not the package for this key$/)
    const version = clone()
    version.version = '0.1.1'
    expect(check(version)).toContain('latest.json says version 0.1.1, expected 0.1.0')
    const gone = new Map(content)
    gone.delete(NAMES[0]!)
    expect(check(manifest, gone)).toEqual([
      `windows-x86_64: ${NAMES[0]} is not in the folder`,
      `windows-x86_64-nsis: ${NAMES[0]} is not in the folder`,
    ])
  })
})

describe('release-version', () => {
  const cargoToml = '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "0.1.0"\nedition = "2024"\n\n[workspace.dependencies]\nx = { version = "9.9.9" }\n'
  const cargoLock = '[[package]]\nname = "spidercleaner"\nversion = "0.1.0"\n\n[[package]]\nname = "spidercleaner-core"\nversion = "0.1.0"\n'
  const pkg = (v: string) => JSON.stringify({ name: 'spidercleaner', version: v })
  const lock = (v: string) => JSON.stringify({ name: 'spidercleaner', version: v, packages: { '': { version: v } } })
  const changelog = '# Changelog\n\n## Unreleased\n\n## 0.1.0 (2026-12-30)\n\n**First release.**\n'
  const base = { cargoToml, cargoLock, packageJson: pkg('0.1.0'), packageLock: lock('0.1.0'), tauriConf: '{}', changelog }
  // What only a tag asks for: the About links switched on and the third-party notices in the tree.
  const ready = { aboutRs: '/// doc\npub const REPOSITORY_PUBLISHED: bool = true;\n', notices: 'Third-party notices for SpiderCleaner\n\nx\n' }
  const feed = (repository: string) =>
    JSON.stringify({ plugins: { updater: { endpoints: [`https://github.com/${repository}/releases/latest/download/latest.json`] } } })

  it('reads the version the app is built with', async () => {
    const { workspaceVersion, lockedVersion } = await releaseVersion()
    expect(workspaceVersion(cargoToml)).toBe('0.1.0')
    expect(workspaceVersion('[package]\nversion = "1.0.0"\n')).toBeUndefined()
    expect(lockedVersion(cargoLock, 'spidercleaner')).toBe('0.1.0')
    expect(lockedVersion(cargoLock, 'spider')).toBeUndefined()
  })

  it('passes when everything agrees, with and without a tag', async () => {
    const { checkRelease } = await releaseVersion()
    expect(checkRelease(base)).toEqual({ version: '0.1.0', problems: [] })
    expect(checkRelease({ ...base, ...ready, tag: 'v0.1.0' })).toEqual({ version: '0.1.0', problems: [] })
    expect(checkRelease({ ...base, tauriConf: '{"version":"0.1.0"}' }).problems).toEqual([])
  })

  it('stops a release whose numbers differ', async () => {
    const { checkRelease } = await releaseVersion()
    expect(checkRelease({ ...base, ...ready, tag: 'v0.1.1' }).problems).toEqual(['the tag is v0.1.1, the sources are version 0.1.0 (expected tag v0.1.0)'])
    expect(checkRelease({ ...base, ...ready, tag: '0.1.0' }).problems).toHaveLength(1)
    expect(checkRelease({ ...base, packageJson: pkg('0.1.1') }).problems).toEqual(['desktop/package.json says 0.1.1, Cargo.toml says 0.1.0'])
    expect(checkRelease({ ...base, packageLock: lock('0.0.9') }).problems).toHaveLength(2)
    expect(checkRelease({ ...base, cargoLock: cargoLock.replace('"0.1.0"', '"0.0.9"') }).problems).toHaveLength(1)
    expect(checkRelease({ ...base, tauriConf: '{"version":"2.0.0"}' }).problems).toHaveLength(1)
    // A heading without text is not a changelog entry.
    expect(checkRelease({ ...base, ...ready, tag: 'v0.1.0', changelog: '## 0.1.0 (2026-12-30)\n\n## 0.0.1\n\nx\n' }).problems).toHaveLength(1)
  })

  it('stops a tag while About has no links or the third-party notices are missing', async () => {
    const { checkRelease, linksPublished } = await releaseVersion()
    const off = 'pub const REPOSITORY_PUBLISHED: bool = false;\n'
    expect(linksPublished(off)).toBe(false)
    expect(linksPublished(ready.aboutRs)).toBe(true)
    // Only the declaration counts, not a line that mentions it.
    expect(linksPublished('// pub const REPOSITORY_PUBLISHED: bool = true;\n' + off)).toBe(false)
    expect(checkRelease({ ...base, ...ready, aboutRs: off, tag: 'v0.1.0' }).problems).toEqual([
      'desktop/src-tauri/src/about.rs still has REPOSITORY_PUBLISHED = false: About would show no links',
    ])
    expect(checkRelease({ ...base, ...ready, notices: undefined, tag: 'v0.1.0' }).problems).toEqual([
      'desktop/src-tauri/THIRD-PARTY-NOTICES.txt is missing: run scripts/third-party-notices.mjs',
    ])
    expect(checkRelease({ ...base, ...ready, notices: '', tag: 'v0.1.0' }).problems).toHaveLength(1)
    expect(checkRelease({ ...base, tag: 'v0.1.0' }).problems).toHaveLength(2)
    // Without a tag (a dry run, a test) neither is asked for.
    expect(checkRelease({ ...base, aboutRs: off }).problems).toEqual([])
  })

  it('finds a page that still says there is no release, and stops a tag for it', async () => {
    const { notReleased, checkRelease, NOT_RELEASED_WORDS } = await releaseVersion()
    expect(NOT_RELEASED_WORDS).toEqual(['nothing is released', 'not released', 'no release exists', 'no download'])
    expect(notReleased('# App\n\nIn development, not released yet.\n')).toEqual([{ line: 3, words: 'not released' }])
    // Across a line break, in a quoted block, in the address of a badge, and in any letter case.
    expect(notReleased('> **Status:** nothing is\n> released, and there is no\n> download.\n')).toEqual([
      { line: 1, words: 'nothing is released' },
      { line: 2, words: 'no download' },
    ])
    expect(notReleased('<img src="https://example.com/badge/x-not%20released-111">')).toEqual([{ line: 1, words: 'not%20released' }])
    expect(notReleased('<p>No release exists yet.</p>\n<span>No download</span>')).toHaveLength(2)
    // A released page, and words that only look alike.
    expect(notReleased('Download the installer from the release page. It was released on Monday.\nNo downloads are counted.')).toEqual([])
    expect(notReleased('Released. Every download is signed.')).toEqual([])
    // In Markdown a code span and a code block are a mention: the checklist names the words that way.
    const mention = 'The check looks for `not released` and\n\n```bash\ngrep "nothing is released"\n```\n\nIt is not released.\n'
    expect(notReleased(mention, { markdown: true })).toEqual([{ line: 7, words: 'not released' }])
    expect(notReleased(mention)).toHaveLength(3)

    const pages = [
      { path: 'README.md', text: 'Nothing is released.\n' },
      { path: 'Website/index.html', text: '<p>ok</p>\n<p>There is no download yet.</p>\n' },
      { path: 'docs/fine.md', text: 'Install it.\n' },
    ]
    expect(checkRelease({ ...base, ...ready, pages, tag: 'v0.1.0' }).problems).toEqual([
      'README.md:1 still says "Nothing is released": with this tag a release exists',
      'Website/index.html:2 still says "no download": with this tag a release exists',
    ])
    expect(checkRelease({ ...base, ...ready, pages: [pages[2]!], tag: 'v0.1.0' }).problems).toEqual([])
    // Without a tag (a dry run, a test) the pages are not asked.
    expect(checkRelease({ ...base, pages }).problems).toEqual([])
  })

  it('names in the checklist every file that says there is no release today', async () => {
    const { notReleased, publicPages } = await releaseVersion()
    const pages = publicPages(ROOT)
    // Private notes, build output and other people's packages are no pages of the repository.
    for (const { path } of pages) expect(path).not.toMatch(/(^|\/)(CLAUDE\.md|node_modules|target|Keys|_vm)(\/|$)/)
    expect(pages.map((p) => p.path)).toEqual(expect.arrayContaining(['README.md', 'docs/releasing.md', 'Website/index.html']))
    const saying = pages.filter(({ path, text }) => notReleased(text, { markdown: path.endsWith('.md') }).length > 0).map((p) => p.path)
    // The item of docs/releasing.md that lists them, up to the next item. After the first release no file
    // says it any more and this holds for an empty list.
    const checklist = readFileSync(join(ROOT, 'docs', 'releasing.md'), 'utf8')
    const item = /- \[.\] \*\*The pages that say there is no release yet\.\*\*[^]*?(?=\n- \[)/.exec(checklist)?.[0] ?? ''
    expect(item).toContain('node scripts/release-version.mjs --tag')
    for (const path of saying) {
      if (path === 'docs/releasing.md') expect(item).toContain('this page')
      else expect(item, path).toContain(`\`${path}\``)
    }
  })

  it('finds no such page in the sources, and the About links switched on, now that a release exists', async () => {
    const { notReleased, publicPages, linksPublished } = await releaseVersion()
    const saying = publicPages(ROOT).flatMap(({ path, text }) => notReleased(text, { markdown: path.endsWith('.md') }).map(({ line, words }) => `${path}:${line} ${words}`))
    expect(saying).toEqual([])
    expect(linksPublished(readFileSync(join(ROOT, 'desktop', 'src-tauri', 'src', 'about.rs'), 'utf8'))).toBe(true)
    // The changelog has the entry of the first release, below a part for what comes next.
    const changelog = readFileSync(join(ROOT, 'CHANGELOG.md'), 'utf8')
    const parts = [...changelog.matchAll(/^## (.+)$/gm)].map((m) => m[1])
    expect(parts[0]).toBe('Unreleased')
    expect(parts).toContain('0.1.0 (2026-12-25)')
    expect(parts[1]).toMatch(/^0\.2\.4 \(20\d\d-\d\d-\d\d\)$/)
    expect(parts[2]).toBe('0.2.3 (2026-12-31)')
    expect(parts[3]).toBe('0.2.2 (2026-12-27)')
    expect(parts[4]).toBe('0.2.1 (2026-12-27)')
    expect(parts[5]).toBe('0.2.0 (2026-12-26)')
    const { changelogNotes } = await latestJson()
    expect(changelogNotes(changelog, '0.1.0')).toMatch(/^\*\*The first version: /)
    expect(changelogNotes(changelog, '0.2.0')).toMatch(/^\*\*Every application shows its own icon and its size, /)
    expect(changelogNotes(changelog, '0.2.1')).toMatch(/^\*\*The list of applications can be sorted and filtered, /)
    expect(changelogNotes(changelog, '0.2.1')).toMatch(/\*\*Before you update \(macOS\)\.\*\*/)
    expect(changelogNotes(changelog, '0.2.2')).toMatch(/^\*\*On macOS the applications show their own icons\.\*\*/)
    expect(changelogNotes(changelog, '0.2.3')).toMatch(/^\*\*Linux: a security fix in two libraries\.\*\*/)
    expect(changelogNotes(changelog, '0.2.4')).toMatch(/^\*\*Linux: a security fix in a library\.\*\*/)
    expect(changelog).not.toMatch(/This text is prepared/)
  })

  it('stops a release from a repository the app would not ask for updates', async () => {
    const { checkRelease, repositoryProblems } = await releaseVersion()
    const here = 'https://github.com/Fahed-Alhammadi/SpiderCleaner'
    expect(repositoryProblems(feed('Fahed-Alhammadi/SpiderCleaner'), 'Fahed-Alhammadi/SpiderCleaner', here)).toEqual([])
    // GitHub ignores letter case in an owner and a name.
    expect(repositoryProblems(feed('Fahed-Alhammadi/SpiderCleaner'), 'fahed-alhammadi/spidercleaner', here)).toEqual([])
    for (const other of ['Fahed-Alhammadi/spider-cleaner', 'someone-else/SpiderCleaner', 'Fahed-Alhammadi/SpiderCleaner2']) {
      const problems = repositoryProblems(feed('Fahed-Alhammadi/SpiderCleaner'), other, here)
      expect(problems, other).toHaveLength(2)
      expect(problems[0]).toContain('the app asks')
      expect(problems[1]).toContain('scripts/latest-json.mjs')
    }
    // An address that is not the file the app reads, more than one address, and none at all.
    expect(repositoryProblems(JSON.stringify({ plugins: { updater: { endpoints: [`${here}/releases/download/v1/latest.json`] } } }), 'Fahed-Alhammadi/SpiderCleaner', here)).toHaveLength(1)
    expect(repositoryProblems(JSON.stringify({ plugins: { updater: { endpoints: [`${here}/releases/latest/download/latest.json`, 'https://example.com/latest.json'] } } }), 'Fahed-Alhammadi/SpiderCleaner', here)).toHaveLength(1)
    expect(repositoryProblems('{}', 'Fahed-Alhammadi/SpiderCleaner', here)).toHaveLength(1)
    expect(repositoryProblems(feed('a/b'), 'not a repository', here)).toEqual(['"not a repository" is not OWNER/NAME'])
    expect(checkRelease({ ...base, tauriConf: feed('Fahed-Alhammadi/SpiderCleaner'), repository: 'Fahed-Alhammadi/SpiderCleaner' }).problems).toEqual([])
    expect(checkRelease({ ...base, tauriConf: feed('Fahed-Alhammadi/SpiderCleaner'), repository: 'fork/SpiderCleaner' }).problems).toHaveLength(2)
  })

  it('agrees for the sources as they are', async () => {
    const { checkRelease } = await releaseVersion()
    const read = (...p: string[]) => readFileSync(join(ROOT, ...p), 'utf8')
    const { version, problems } = checkRelease({
      cargoToml: read('Cargo.toml'),
      cargoLock: read('Cargo.lock'),
      packageJson: read('desktop', 'package.json'),
      packageLock: read('desktop', 'package-lock.json'),
      tauriConf: read('desktop', 'src-tauri', 'tauri.conf.json'),
      changelog: read('CHANGELOG.md'),
      // The repository the app asks is the one the release scripts write.
      repository: 'Fahed-Alhammadi/SpiderCleaner',
    })
    expect(problems).toEqual([])
    expect(version).toMatch(/^\d+\.\d+\.\d+/)
  })
})

describe('third-party-notices', () => {
  it('lists the crates the app links and leaves out what only builds or tests', async () => {
    const { linkedCrates } = await notices()
    const pkg = (name: string, source: string | null = 'registry+https://github.com/rust-lang/crates.io-index') => ({
      id: name,
      name,
      version: '1.0.0',
      source,
      license: 'MIT',
      repository: `https://example.com/${name}`,
      manifest_path: `/registry/${name}-1.0.0/Cargo.toml`,
    })
    const dep = (pkg: string, ...kinds: (string | null)[]) => ({ pkg, dep_kinds: kinds.map((kind) => ({ kind, target: null })) })
    const metadata = {
      packages: [pkg('spidercleaner', null), pkg('spidercleaner-core', null), pkg('linked'), pkg('deep'), pkg('only-build'), pkg('only-dev'), pkg('both'), pkg('unused')],
      resolve: {
        nodes: [
          { id: 'spidercleaner', deps: [dep('spidercleaner-core', null), dep('only-build', 'build'), dep('only-dev', 'dev'), dep('both', 'build', null)] },
          { id: 'spidercleaner-core', deps: [dep('linked', null)] },
          { id: 'linked', deps: [dep('deep', null)] },
          { id: 'only-build', deps: [dep('unused', null)] },
          { id: 'deep', deps: [] },
          { id: 'both', deps: [] },
        ],
      },
    }
    const found = linkedCrates(metadata)
    // Our own crates are not third-party, and the list is sorted.
    expect(found.map((c) => c.name)).toEqual(['both', 'deep', 'linked'])
    expect(found[0]).toMatchObject({ version: '1.0.0', license: 'MIT', dir: '/registry/both-1.0.0' })
    expect(() => linkedCrates({ packages: [], resolve: { nodes: [] } })).toThrow()
  })

  it('lists the npm packages of the interface and leaves out the build tools', async () => {
    const { runtimePackages } = await notices()
    const lock = {
      packages: {
        '': { dependencies: { react: '^19', 'react-dom': '^19' }, devDependencies: { vite: '^8' } },
        'node_modules/react': { version: '19.0.0', license: 'MIT' },
        'node_modules/react-dom': { version: '19.0.0', license: 'MIT', dependencies: { scheduler: '^0.27' }, peerDependencies: { react: '^19' } },
        'node_modules/scheduler': { version: '0.27.0', license: 'MIT' },
        // A second copy of a package below the one that needs it wins over the one at the top.
        'node_modules/react-dom/node_modules/scheduler': { version: '0.26.0' },
        'node_modules/vite': { version: '8.0.0', license: 'MIT', dependencies: { rollup: '^5' } },
        'node_modules/rollup': { version: '5.0.0', license: 'MIT' },
      },
    }
    expect(runtimePackages(lock).map((p) => `${p.name} ${p.version} ${p.license}`)).toEqual(['react 19.0.0 MIT', 'react-dom 19.0.0 MIT', 'scheduler 0.26.0 not named'])
    expect(runtimePackages({})).toEqual([])
  })

  it('writes each license text once and always in the same order', async () => {
    const { render, clean } = await notices()
    expect(clean('\uFEFFMIT  \r\n\r\ntext\t\r\n\r\n')).toBe('MIT\n\ntext')
    const crates = [
      { name: 'a', version: '1.0.0', license: 'MIT', repository: 'https://example.com/a', texts: ['MIT text'] },
      { name: 'b', version: '2.0.0', license: 'MIT OR Apache-2.0', repository: '', texts: ['MIT text', 'Apache text'] },
      { name: 'c', version: '3.0.0', license: 'ISC', repository: '', texts: [] },
    ]
    const npm = [{ name: 'react', version: '19.0.0', license: 'MIT', texts: ['MIT text'] }]
    const text = render({ crates, npm })
    expect(text.startsWith('Third-party notices for SpiderCleaner\n')).toBe(true)
    expect(text).toContain('Rust crates (3)')
    // The address has a line of its own: with it the line would be longer than the block the app shows.
    expect(text).toContain('a 1.0.0  [MIT]\n    https://example.com/a\n')
    expect(text).toContain('npm packages in the interface (1)')
    expect(text).toContain('Carried by: a 1.0.0, b 2.0.0, react 19.0.0')
    expect(text.split('MIT text')).toHaveLength(2)
    // A package without a license file is said to have none.
    expect(text).toMatch(/carry no license file of their own[^]*\nc 3\.0\.0\n/)
    expect(text.indexOf('MIT text')).toBeLessThan(text.indexOf('Apache text'))
    expect(render({ crates: [...crates].reverse(), npm })).not.toBe('')
    expect(render({ crates, npm })).toBe(text)
  })

  it('writes no line the app would have to break a second time, and changes no word of a license', async () => {
    const { render, wrap, WIDTH, LINES_NOTE } = await notices()
    expect(WIDTH).toBe(100)
    const long = `   Redistribution ${'and use in source and binary forms '.repeat(8)}is permitted.`
    const address = `https://example.com/${'x'.repeat(120)}`
    const license = ['Short line', long, '', address].join('\n')
    const many = Array.from({ length: 30 }, (_, i) => ({
      name: `some-crate-${i}`,
      version: '1.0.0',
      license: 'Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT',
      repository: 'https://example.com/a-repository-with-a-long-name/some-crate',
      texts: [license],
    }))
    const text = render({ crates: many, npm: [] })
    for (const line of text.split('\n')) {
      // Only a single word that is longer than a line (an address) stays long.
      if (line.length > WIDTH) expect(line.trim()).not.toContain(' ')
    }
    expect(text).toContain(address)
    expect(text.split('\n').some((line) => line.length > WIDTH)).toBe(true)
    // So the file must not say that no line is longer. It says what is true: broken at spaces, a single
    // long word stays whole.
    const head = text.slice(0, text.indexOf('Rust crates (')).split(/\s+/).join(' ')
    expect(head).not.toMatch(/no line is longer/i)
    expect(head).toContain(LINES_NOTE)
    expect(LINES_NOTE).toContain(`longer than ${WIDTH} characters was broken at a space`)
    expect(LINES_NOTE).toMatch(/single word that is longer than that, such as an address, stays on one line/)
    // The long line was broken at spaces: its words, in order, are all there, and it keeps its indent.
    const start = text.indexOf('   Redistribution')
    const end = text.indexOf('is permitted.', start) + 'is permitted.'.length
    expect(text.slice(start, end).trim().split(/\s+/).join(' ')).toBe(long.trim().split(/\s+/).join(' '))
    expect(text.slice(start, end).split('\n').every((line) => line.startsWith('   ') && line.length <= WIDTH)).toBe(true)
    // The list of the packages that carry a text is broken too, between two packages, with an indent.
    expect(text).toMatch(/\nCarried by: some-crate-0 1\.0\.0, [^\n]{1,90} 1\.0\.0,\n {4}some-crate-\d+ 1\.0\.0,/)
    expect(wrap('short')).toEqual(['short'])
    expect(wrap(`${'a'.repeat(60)} ${'b'.repeat(60)}`, '  ')).toEqual(['a'.repeat(60), `  ${'b'.repeat(60)}`])
  })

  it('names the row of About by the name the window gives it', async () => {
    const { render, ABOUT_LICENSE_ROW } = await notices()
    const { t } = await import('../src/text')
    expect(ABOUT_LICENSE_ROW).toBe(t.about.document.license)
    expect(render({ crates: [], npm: [] })).toContain(`(see "${t.about.document.license}" in About)`)
  })

  it('is in the tree where the app includes it', async () => {
    const { NOTICES } = await notices()
    const text = readFileSync(join(ROOT, NOTICES), 'utf8')
    expect(text.startsWith('Third-party notices for SpiderCleaner\n')).toBe(true)
    // As the script writes it now: the row of About by its name, and no line the app must break again.
    const { t } = await import('../src/text')
    expect(text).toContain(`(see "${t.about.document.license}" in About)`)
    for (const line of text.split('\n')) if (line.length > 100) expect(line.trim()).not.toContain(' ')
    // What the file says about its own lines is true of it: it has a line of more than 100 characters (an
    // address in a license text), so it must not claim that it has none.
    const { LINES_NOTE } = await notices()
    const head = text.slice(0, text.indexOf('Rust crates (')).split(/\s+/).join(' ')
    expect(head).toContain(LINES_NOTE)
    expect(head).not.toMatch(/no line is longer/i)
    // Every crate and npm package the app names as a direct dependency is listed.
    for (const name of ['tauri', 'tauri-plugin-updater', 'cap-std', 'rusqlite', 'react', 'react-dom', 'lucide-react']) {
      expect(text, name).toMatch(new RegExp(`^${name} \\d`, 'm'))
    }
  })
})

describe('the bundle and updater settings the release relies on', () => {
  const dir = join(ROOT, 'desktop', 'src-tauri')
  const config = JSON.parse(readFileSync(join(dir, 'tauri.conf.json'), 'utf8'))

  it('reads the update list from the latest release, never from the GitHub API', () => {
    expect(config.plugins.updater.endpoints).toEqual([
      'https://github.com/Fahed-Alhammadi/SpiderCleaner/releases/latest/download/latest.json',
    ])
    expect(config.plugins.updater.requireSignedVersion).toBe(true)
    // The sign job makes the signatures. With this option on, the build job would ask for the key.
    expect(config.bundle.createUpdaterArtifacts).toBeUndefined()
  })

  it('installs for the current user on Windows, with no MSI', () => {
    expect(config.bundle.targets).toEqual(['nsis', 'appimage', 'deb', 'app', 'dmg'])
    expect(config.bundle.windows.nsis.installMode).toBe('currentUser')
    expect(config.bundle.windows.webviewInstallMode.type).toBe('downloadBootstrapper')
  })

  it('leaves no key of the installer behind on Windows, and touches nobody else\'s', () => {
    // Tauri's uninstaller keeps HKCU\\Software\\<publisher>\\<product> unless "Delete the application data" is ticked.
    const hooks = readFileSync(join(dir, config.bundle.windows.nsis.installerHooks), 'utf8')
    const lines = hooks.split('\n').map((line) => line.trim()).filter((line) => line && !line.startsWith(';'))
    expect(lines).toEqual([
      '!macro NSIS_HOOK_POSTUNINSTALL',
      // Not in an update: the next version reads its folder there.
      '${If} $UpdateMode <> 1',
      'DeleteRegValue HKCU "${MANUPRODUCTKEY}" ""',
      'DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"',
      // Never without /ifempty: other programs of the same publisher have their keys there.
      'DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"',
      'DeleteRegKey /ifempty HKCU "${MANUKEY}"',
      '${EndIf}',
      '!macroend',
    ])
    // The finished installer is asked too, before every release and in both trials on the test machine.
    for (const script of ['release-files-windows.ps1', 'release-trial-windows.ps1', 'update-trial-windows.ps1']) {
      const text = readFileSync(join(ROOT, 'scripts', script), 'utf8')
      expect(text, script).toContain("$vendorKey = 'HKCU:\\Software\\Fahed Alhammadi\\SpiderCleaner'")
      expect(text, script).toMatch(/\$left \+= \$vendorKey/)
    }
  })

  it('puts the polkit action of the Linux adapter into the .deb, and nothing else', () => {
    const files = config.bundle.linux.deb.files as Record<string, string>
    expect(Object.keys(files)).toEqual(['/usr/share/polkit-1/actions/io.spidercleaner.desktop.policy'])
    const source = join(dir, Object.values(files)[0]!)
    expect(existsSync(source)).toBe(true)
    expect(source).toBe(join(ROOT, 'crates', 'adapter-linux', 'polkit', 'io.spidercleaner.desktop.policy'))
    // A recommendation, not a dependency: without pkexec the app still lists and says why it cannot uninstall.
    expect(config.bundle.linux.deb.recommends).toEqual(['pkexec'])
    expect(config.bundle.linux.deb.depends).toBeUndefined()
  })
})

describe('the gate "CI passed for this commit" in the release workflow', () => {
  const release = readFileSync(join(ROOT, '.github', 'workflows', 'release.yml'), 'utf8')
  const ci = readFileSync(join(ROOT, '.github', 'workflows', 'ci.yml'), 'utf8')

  /** The jobs of a full run that passed, as the gate reads them: "conclusion<TAB>name". */
  const FULL = [
    'What changed (code or only texts)',
    'Test (ubuntu-latest)',
    'Test (macos-26)',
    'Test (windows-latest)',
    'Real Linux (ubuntu:26.04)',
    'Real Linux (ubuntu:24.04)',
    'Real Linux (debian:13)',
    'Real Linux (apt flow through the app, container)',
    'Real Windows (dummy applications)',
    'Window layout (small window and 200 percent)',
    'Texts and pages (the tests that read them)',
    'Lint workflows',
    'audit',
  ]
  const lines = (jobs: string[], conclusion = (_name: string) => 'success') => jobs.map((name) => `${conclusion(name)}\t${name}`).join('\n') + '\n'
  /** What GitHub shows for a push that changed only a text: the heavy jobs skipped, the run green. */
  const HEAVY = ['Test (', 'Real Linux (', 'Real Windows (', 'Window layout (']
  const textsOnly = lines(FULL, (name) => (HEAVY.some((start) => name.startsWith(start)) ? 'skipped' : 'success'))

  it('counts a run for a push or a run by hand, never the weekly run that only audits', () => {
    const list = /gh run list --workflow ci\.yml(?:[^\n]*\\\n)*[^\n]*/.exec(release)?.[0] ?? ''
    expect(list).toContain('--commit "$GITHUB_SHA"')
    expect(list).toContain('--status success')
    expect(list).toContain('select(.event == "push" or .event == "workflow_dispatch")')
    expect(list).not.toMatch(/schedule|pull_request/)
    // Each such run is handed to the script, and only a run it accepts lets the release go on.
    const gate = /- name: The commit is on main and CI passed for it\n([^]*?)\n\n {2}build:\n/.exec(release)?.[1] ?? ''
    expect(gate).toMatch(/if node scripts\/ci-full-run\.mjs "\$RUNNER_TEMP\/ci-jobs-\$run\.txt"; then\n\s+full="\$run"\n/)
    expect(gate).toMatch(/if \[ -n "\$full" \]; then\n[^\n]*\n\s+exit 0\n/)
    // Otherwise only an earlier full run of the same code does. The script needs the whole history for that.
    expect(gate).toMatch(/if \[ -n "\$failed" \] \|\| ! node scripts\/ci-changes\.mjs --tested "\$\{first#\* \}"; then\n[^\n]*::error::[^\n]*\n\s+exit 1\n\s+fi$/)
    expect(/\n {2}check:\n([^]*?)\n {2}build:\n/.exec(release)?.[1]).toContain('          fetch-depth: 0\n')
    // The list of the jobs has one home, the script. The workflow keeps no copy of it.
    expect(gate).not.toContain("<<'JOBS'")
    // The same lines the script reads.
    expect(gate).toContain(`--jq '.jobs[] | "\\(.conclusion)\\t\\(.name)"'`)
  })

  it('names every job of ci.yml, as often as its matrix makes it', async () => {
    const { FULL_RUN_JOBS } = await fullRun()
    const wanted = FULL_RUN_JOBS.map(([count, name]) => [String(count), name] as [string, string])
    // The names GitHub gives the jobs: `name:` of a job, or its key when it has none. A matrix value in
    // the name is cut off: the prefix up to it is what the gate looks for.
    const jobs = [...ci.slice(ci.indexOf('\njobs:\n')).matchAll(/^ {2}([a-z-]+):\n(?: {4}name: ([^\n]+)\n)?/gm)].map((m) => (m[2] ?? m[1]!).split('${{')[0]!)
    // The one job a full run never has: it runs in the weekly run only, and is skipped in every other.
    const WEEKLY = 'Weekly audit issue (only for a finding)'
    expect(/\n  audit-issue:\n([^]*?)$/.exec(ci)?.[1]).toContain("github.event_name == 'schedule'")
    // Its name must not start like a job the gate counts.
    for (const [, name] of wanted) expect(WEEKLY.startsWith(name), name).toBe(false)
    expect(jobs).toEqual(['What changed (code or only texts)', 'Test (', 'Real Linux (', 'Real Linux (apt flow through the app, container)', 'Real Windows (dummy applications)', 'Window layout (small window and 200 percent)', 'Texts and pages (the tests that read them)', 'Lint workflows', 'audit', WEEKLY])
    // The gate asks for the macOS test job by name as well: the real macOS tests are its last steps, so
    // three test jobs of other systems must not do. That name has the matrix value in it.
    const MAC = 'Test (macos-'
    expect(wanted.filter(([, name]) => name === MAC)).toEqual([['1', MAC]])
    const systems = (/\n {8}os: \[([^\]]+)\]\n/.exec(ci)?.[1] ?? '').split(', ')
    expect(systems.filter((os) => `Test (${os})`.startsWith(MAC))).toEqual(['macos-26'])
    for (const [count, name] of wanted.filter(([, name]) => name !== MAC)) {
      expect(Number(count), name).toBeGreaterThan(0)
      expect(jobs.some((job) => job.startsWith(name)), name).toBe(true)
    }
    // Every job of ci.yml is asked for, and the matrix sizes are the ones written in ci.yml.
    for (const job of jobs.filter((name) => name !== WEEKLY)) expect(wanted.some(([, name]) => job.startsWith(name)), job).toBe(true)
    const size = (key: string) => (new RegExp(`${key}: \\[([^\\]]+)\\]`).exec(ci)?.[1] ?? '').split(',').length
    const asked = Object.fromEntries(wanted.map(([count, name]) => [name, Number(count)]))
    expect(asked['Test (']).toBe(size('os'))
    // The three images and the one job that drives the app.
    expect(asked['Real Linux (']).toBe(size('image') + 1)
    // The made-up full run of these tests has exactly these jobs. Two jobs are asked for twice: the job
    // that drives the app (it is also a "Real Linux (") and the macOS test job (it is also a "Test (").
    expect(FULL).toHaveLength(wanted.reduce((sum, [count]) => sum + Number(count), 0) - 2)
  })

  it('accepts a full run that passed, and no run with a job that was skipped, failed or cancelled', async () => {
    const { fullRunProblems } = await fullRun()
    expect(fullRunProblems(lines(FULL))).toEqual([])
    // A push of texts: green on GitHub, and not a full run.
    const problems = fullRunProblems(textsOnly)
    expect(problems).toEqual([
      '"Test (" passed 0 times, expected 3',
      '"Test (macos-" passed 0 times, expected 1',
      '"Real Linux (" passed 0 times, expected 4',
      '"Real Linux (apt flow" passed 0 times, expected 1',
      '"Real Windows (" passed 0 times, expected 1',
      '"Window layout (" passed 0 times, expected 1',
    ])
    // One skipped job is enough, whichever it is.
    for (const name of FULL) {
      expect(fullRunProblems(lines(FULL, (job) => (job === name ? 'skipped' : 'success'))), name).not.toEqual([])
      expect(fullRunProblems(lines(FULL.filter((job) => job !== name))), name).not.toEqual([])
    }
    // The macOS job that found no runner and was cancelled, and a job that failed.
    expect(fullRunProblems(lines(FULL, (job) => (job === 'Test (macos-26)' ? 'cancelled' : 'success')))).toEqual([
      '"Test (" passed 2 times, expected 3',
      '"Test (macos-" passed 0 times, expected 1',
      '"Test (macos-26)" did not pass (cancelled)',
    ])
    // Three test jobs that passed are not enough when none of them is the macOS one: the real macOS tests
    // are steps of that job.
    expect(fullRunProblems(lines(FULL.map((job) => (job === 'Test (macos-26)' ? 'Test (ubuntu-24.04)' : job))))).toEqual(['"Test (macos-" passed 0 times, expected 1'])
    // A full run from before 2026-12-26, when the real macOS tests were a job of their own, still counts:
    // the job "changes" compares with such runs.
    expect(fullRunProblems(lines([...FULL, 'Real macOS (dummy application to the Trash)']))).toEqual([])
    expect(fullRunProblems(lines([...FULL, 'Real macOS (dummy application to the Trash)'], (job) => (job.startsWith('Real macOS') ? 'cancelled' : 'success')))).toEqual([
      '"Real macOS (dummy application to the Trash)" did not pass (cancelled)',
    ])
    expect(fullRunProblems(lines([...FULL, 'A new job'], (job) => (job === 'A new job' ? 'failure' : 'success')))).toEqual(['"A new job" did not pass (failure)'])
    // A job that is still running has no result yet, and no jobs at all is no run.
    expect(fullRunProblems(lines(FULL, (job) => (job === 'audit' ? 'null' : 'success')))).not.toEqual([])
    expect(fullRunProblems('').length).toBeGreaterThan(0)
  })

  // The step of the workflow itself, with a stand-in for gh and for the question about the code. Linux only there.
  it.skipIf(process.platform === 'win32')('lets a tag through with a full run of its code, and refuses it without one', () => {
    const step = /- name: The commit is on main and CI passed for it\n[^]*?\n {8}run: \|\n([^]*?)\n\n {2}build:\n/.exec(release)?.[1] ?? ''
    const gate = step.replace(/^ {10}/gm, '')
    const dir = mkdtempSync(join(tmpdir(), 'release-gate-'))
    const ask = (input: { compare?: string; runs: string; failed?: string; jobs: string; tested: number }) => {
      const say = (name: string, text: string) => writeFileSync(join(dir, name), text)
      say('compare', input.compare ?? 'identical\n')
      say('runs', input.runs)
      say('failed', input.failed ?? '')
      say('jobs', input.jobs)
      say('asked', '')
      writeFileSync(
        join(dir, 'gh'),
        `#!/bin/sh\ncd '${dir}'\ncase "$*" in\n"api repos/o/r/compare/main...abc "*) cat compare ;;\n"run list --workflow ci.yml --commit abc --status success "*) cat runs ;;\n"run list --workflow ci.yml --commit abc --status failure "*) cat failed ;;\n"api --paginate repos/o/r/actions/runs/"*) cat jobs ;;\n*) exit 9 ;;\nesac\n`,
        { mode: 0o755 },
      )
      writeFileSync(join(dir, 'node'), `#!/bin/sh\ncase "$1" in *ci-changes.mjs) echo "$2 $3" >> '${dir}/asked'; exit ${input.tested} ;; esac\nexec '${process.execPath}' "$@"\n`, { mode: 0o755 })
      const { status } = spawnSync('bash', ['-e', '-c', gate], { cwd: ROOT, encoding: 'utf8', env: { PATH: `${dir}:${process.env.PATH ?? ''}`, GH_REPO: 'o/r', DEFAULT_BRANCH: 'main', GITHUB_SHA: 'abc', RUNNER_TEMP: dir } })
      return [status, readFileSync(join(dir, 'asked'), 'utf8')]
    }
    try {
      // Its own full run: nothing more is asked.
      expect(ask({ runs: '11 40\n', jobs: lines(FULL), tested: 1 })).toEqual([0, ''])
      // A run that skipped the builds: the earlier proof decides, asked with the number of the first run.
      expect(ask({ runs: '11 40\n12 44\n', jobs: textsOnly, tested: 0 })).toEqual([0, '--tested 40\n'])
      expect(ask({ runs: '11 40\n', jobs: textsOnly, tested: 1 })).toEqual([1, '--tested 40\n'])
      // A run of this commit failed, no run passed, or the commit is not on main.
      expect(ask({ runs: '11 40\n', failed: '12\n', jobs: textsOnly, tested: 0 })).toEqual([1, ''])
      expect(ask({ runs: '', jobs: lines(FULL), tested: 0 })).toEqual([1, ''])
      expect(ask({ compare: 'ahead\n', runs: '11 40\n', jobs: lines(FULL), tested: 0 })).toEqual([1, ''])
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })

  it('ends with an error for a run of texts only, when the workflow asks', () => {
    const run = (text: string) => {
      const dir = mkdtempSync(join(tmpdir(), 'ci-full-run-'))
      try {
        writeFileSync(join(dir, 'jobs.txt'), text)
        execFileSync(process.execPath, [join(ROOT, 'scripts', 'ci-full-run.mjs'), join(dir, 'jobs.txt')], { stdio: 'pipe' })
        return 0
      } catch (error) {
        return (error as { status: number }).status
      } finally {
        rmSync(dir, { recursive: true, force: true })
      }
    }
    expect(run(lines(FULL))).toBe(0)
    expect(run(textsOnly)).toBe(1)
  })

  it('keeps the signing secrets of the Mac away from every job that runs npm or cargo', () => {
    const job = (name: string) => new RegExp(`\\n  ${name}:\\n([^]*?)(?=\\n  [a-z-]+:\\n|$)`).exec(release)?.[1] ?? ''
    const build = job('macos')
    const pack = job('macos-package')
    expect(build).not.toBe('')
    expect(pack).not.toBe('')
    expect(build).not.toContain('secrets.')
    expect(build).not.toContain('environment:')
    expect(build).toContain('--no-sign')
    // The job that holds the certificate checks nothing out and runs no package manager and no build.
    for (const never of ['actions/checkout', 'npm ', 'cargo ', 'rustup ', 'node ', 'tauri']) {
      expect(pack.split('\n').filter((line) => !line.trim().startsWith('#')).join('\n'), never).not.toContain(never)
    }
    expect(pack).toContain("environment: ${{ github.event_name == 'push' && 'desktop-release' || '' }}")
    // The same for the Windows and Linux build.
    expect(job('build')).not.toContain('secrets.')
  })
})

describe('what a CI run tests: code, or only texts', () => {
  const ci = readFileSync(join(ROOT, '.github', 'workflows', 'ci.yml'), 'utf8')
  const job = (name: string) => new RegExp(`\\n  ${name}:\\n([^]*?)(?=\\n  [a-z-]+:\\n|$)`).exec(ci)?.[1] ?? ''
  const HEAVY = ['test', 'real-linux', 'real-linux-app', 'real-windows', 'window-layout']
  const FULL = 'success\tWhat changed (code or only texts)\nsuccess\tTest (ubuntu-latest)\nsuccess\tTest (macos-26)\nsuccess\tTest (windows-latest)\nsuccess\tReal Linux (ubuntu:26.04)\nsuccess\tReal Linux (ubuntu:24.04)\nsuccess\tReal Linux (debian:13)\nsuccess\tReal Linux (apt flow through the app, container)\nsuccess\tReal Windows (dummy applications)\nsuccess\tWindow layout (small window and 200 percent)\nsuccess\tTexts and pages (the tests that read them)\nsuccess\tLint workflows\nsuccess\taudit\n'
  const TEXTS = FULL.replace(/^success\t(Test|Real|Window)/gm, 'skipped\t$1')
  const sha = (letter: string) => letter.repeat(40)

  it('takes texts, the website and pictures as texts, and everything else as code', async () => {
    const { classify, isText } = await changes()
    for (const path of [
      'README.md',
      'SECURITY.md',
      'CONTRIBUTING.md',
      'docs/development.md',
      'docs/assets/feature-scan.png',
      'Website/index.html',
      'Website/styles.css',
      'Website/fonts/OFL.txt',
      'screenshots/desktop/01-applications.png',
      '.github/ISSUE_TEMPLATE/bug_report.yml',
      '.github/PULL_REQUEST_TEMPLATE.md',
      '.github/pull_request_template.md',
      'assets/brand/proposed/full-1024.png',
    ]) {
      expect(isText(path), path).toBe(true)
    }
    for (const path of [
      '.github/workflows/ci.yml',
      '.github/workflows/pages.yml',
      '.github/dependabot.yml',
      // The Node version every job is set up with.
      '.node-version',
      'scripts/ci-changes.mjs',
      'scripts/real-linux-app.sh',
      'crates/core/src/lib.rs',
      'desktop/src/text.ts',
      'desktop/tests/public-pages.test.ts',
      'desktop/src-tauri/tauri.conf.json',
      'desktop/src-tauri/icons/icon.png',
      'desktop/src-tauri/THIRD-PARTY-NOTICES.txt',
      // A text in a folder of code is code: a build may read it.
      'crates/adapter-linux/README.md',
      'desktop/README.md',
      'scripts/README.md',
      '.github/workflows/README.md',
      'Cargo.toml',
      'Cargo.lock',
      'rust-toolchain.toml',
      '.gitignore',
      '.gitattributes',
      '.gitleaksignore',
      'assets/brand/tools/build_icons.py',
      // The app is built with these two inside.
      'CHANGELOG.md',
      'LICENSE',
      // Not what they look like at first sight.
      'README.md.sh',
      'docs.rs',
      'Website.toml',
      'screenshots',
      'src/docs/main.rs',
      'README.MD',
      'assets/icon.icns',
      '../README.md',
      '/README.md',
      '',
    ]) {
      expect(isText(path), path).toBe(false)
    }
    expect(classify(['README.md'])).toMatchObject({ code: false })
    // The website in a mixed push: it is no code. Alone it starts no run of CI at all.
    expect(classify(['README.md', 'Website/index.html', 'screenshots/x.png'])).toMatchObject({ code: false })
    expect(classify(['docs/a.md', 'crates/core/src/lib.rs'])).toMatchObject({ code: true })
    expect(classify(['.github/workflows/ci.yml']).code).toBe(true)
    expect(classify(['scripts/x.sh']).code).toBe(true)
    // A file moved from docs/ into crates/ is in the list under both names, a deleted file under its old one.
    expect(classify(['docs/notes.md', 'crates/core/notes.md']).code).toBe(true)
    expect(classify(['docs/lib.rs', 'crates/core/src/lib.rs']).code).toBe(true)
    expect(classify(['crates/core/src/old.rs']).code).toBe(true)
    // Nothing found is not "nothing changed".
    expect(classify([])).toMatchObject({ code: true })
    expect(classify(['README.md', 'Cargo.toml']).reason).toContain('Cargo.toml')
  })

  it('takes every file the app is compiled with as code, wherever it lies', async () => {
    const { isText, BUILT_IN } = await changes()
    const sources: string[] = []
    const walk = (dir: string) => {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        if (entry.name === 'target' || entry.name === 'node_modules' || entry.name === 'gen') continue
        const path = join(dir, entry.name)
        if (entry.isDirectory()) walk(path)
        else if (entry.name.endsWith('.rs')) sources.push(path)
      }
    }
    walk(join(ROOT, 'crates'))
    walk(join(ROOT, 'desktop', 'src-tauri'))
    const included: string[] = []
    for (const source of sources) {
      for (const [, target] of readFileSync(source, 'utf8').matchAll(/include_(?:str|bytes)!\(\s*"([^"]+)"\s*\)/g)) {
        included.push(relative(ROOT, join(dirname(source), target!)).split(sep).join('/'))
      }
    }
    // The changelog and the license are among them: About shows both.
    for (const path of BUILT_IN) expect(included, path).toContain(path)
    for (const path of included) expect(isText(path), path).toBe(false)
  })

  it('compares with the nearest commit that CI tested in full, not with the commit before', async () => {
    const { decide } = await changes()
    const far: Record<string, number> = { [sha('a')]: 3, [sha('b')]: 2, [sha('c')]: 1 }
    const input = {
      event: 'push',
      // a: code, full run passed. b: code, its run was cancelled, so it is not in the list. c: texts.
      runs: () => [
        { databaseId: 30, headSha: sha('c'), event: 'push' },
        { databaseId: 10, headSha: sha('a'), event: 'push' },
      ],
      distance: (commit: string) => far[commit],
      jobsOf: (run: number) => (run === 10 ? FULL : TEXTS),
      changed: (base: string) => (base === sha('a') ? ['crates/core/src/lib.rs', 'README.md', 'docs/a.md'] : ['docs/a.md']),
    }
    // The texts are compared with a, so the code of b is seen and tested.
    expect(decide(input)).toMatchObject({ code: true, base: sha('a') })
    // With nothing but texts since a, the heavy jobs are skipped.
    expect(decide({ ...input, changed: () => ['README.md', 'Website/index.html'] })).toMatchObject({ code: false, base: sha('a') })
    // A run for a pull request and the weekly run are no base, nor is a commit that is no ancestor.
    const other = { ...input, changed: () => ['README.md'] }
    expect(decide({ ...other, runs: () => [{ databaseId: 10, headSha: sha('a'), event: 'pull_request' }] }).code).toBe(true)
    expect(decide({ ...other, runs: () => [{ databaseId: 10, headSha: sha('a'), event: 'schedule' }] }).code).toBe(true)
    expect(decide({ ...other, distance: () => undefined }).code).toBe(true)
    // A run by hand of the full workflow is a base like a push run.
    expect(decide({ ...other, runs: () => [{ databaseId: 10, headSha: sha('a'), event: 'workflow_dispatch' }] })).toMatchObject({ code: false })
    // The same for a pull request.
    expect(decide({ ...other, event: 'pull_request' }).code).toBe(false)
  })

  it('answers "code" whenever it is not sure', async () => {
    const { decide } = await changes()
    const sure = {
      event: 'push',
      runs: () => [{ databaseId: 10, headSha: sha('a'), event: 'push' }],
      distance: () => 1,
      jobsOf: () => FULL,
      changed: () => ['README.md'],
    }
    expect(decide(sure).code).toBe(false)
    const never = () => {
      throw new Error('must not be asked')
    }
    // A run by hand tests everything and asks nothing.
    expect(decide({ event: 'workflow_dispatch', runs: never, distance: never, jobsOf: never, changed: never })).toMatchObject({ code: true })
    expect(decide({ ...sure, event: 'schedule' }).code).toBe(true)
    expect(decide({ ...sure, event: '' }).code).toBe(true)
    // No run yet, no full run among them, only runs of texts, an empty list of paths.
    expect(decide({ ...sure, runs: () => [] }).code).toBe(true)
    expect(decide({ ...sure, jobsOf: () => TEXTS }).code).toBe(true)
    expect(decide({ ...sure, jobsOf: () => FULL.replace('success\tTest (macos-26)', 'cancelled\tTest (macos-26)') }).code).toBe(true)
    expect(decide({ ...sure, jobsOf: () => '' }).code).toBe(true)
    expect(decide({ ...sure, changed: () => [] }).code).toBe(true)
    // GitHub or git does not answer.
    const broken = () => {
      throw new Error('HTTP 502\nmore')
    }
    for (const part of ['runs', 'distance', 'jobsOf', 'changed'] as const) {
      const answer = decide({ ...sure, [part]: broken })
      expect(answer, part).toMatchObject({ code: true })
      expect(answer.reason, part).toContain('HTTP 502')
    }
    // It asks only so many runs for their jobs, then stops looking.
    let asked = 0
    const many = Array.from({ length: 50 }, (_, i) => ({ databaseId: i, headSha: i.toString(16).padStart(40, '0'), event: 'push' }))
    const answer = decide({ ...sure, runs: () => many, jobsOf: () => (asked++, TEXTS), maxChecks: 5 })
    expect(answer.code).toBe(true)
    expect(asked).toBe(5)
  })

  // Real repositories in a temp folder: what counts is how git reads the history.
  // They start git many times, which is slow on Windows, hence the long limit.
  describe('after the merge of a pull request that passed', { timeout: 120_000 }, () => {
    const folders: string[] = []
    afterAll(() => folders.forEach((folder) => rmSync(folder, { recursive: true, force: true, maxRetries: 5 })))
    const folder = () => {
      const path = mkdtempSync(join(tmpdir(), 'spidercleaner-ci-'))
      folders.push(path)
      return path
    }
    const gitIn =
      (cwd: string) =>
      (...args: string[]) =>
        execFileSync('git', ['-c', 'user.name=Test', '-c', 'user.email=test@example.com', '-c', 'commit.gpgsign=false', '-c', 'core.autocrlf=false', ...args], { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] })

    /** main with one commit of code and one page, and a pull request `pr` that changes code. */
    function repository() {
      const cwd = folder()
      const git = gitIn(cwd)
      const commit = (file: string, text: string) => {
        writeFileSync(join(cwd, file), text)
        git('add', '-A')
        git('commit', '-q', '-m', `${file}: ${text}`)
        return git('rev-parse', 'HEAD').trim()
      }
      git('init', '-q', '-b', 'main')
      commit('README.md', 'one')
      commit('Cargo.lock', 'one')
      commit('app.rs', 'one')
      git('checkout', '-q', '-b', 'pr')
      const pr = commit('Cargo.lock', 'two')
      git('checkout', '-q', 'main')
      const merge = () => git('merge', '-q', '--no-ff', '-m', 'Merge', 'pr')
      const squash = () => {
        git('merge', '-q', '--squash', 'pr')
        git('commit', '-q', '-m', 'Squashed')
      }
      const ask = async (jobs = FULL, sha = pr, number = 1) => (await changes()).provenByPullRequest({ git, runs: () => [{ databaseId: 7, headSha: sha, number }], jobsOf: () => jobs, runNumber: 2 })
      return { cwd, git, commit, pr, merge, squash, ask }
    }

    it.each(['merge', 'squash'] as const)('does not test its code again, also when texts reached main in between (%s)', async (how) => {
      const plain = repository()
      plain[how]()
      expect(await plain.ask()).toMatchObject({ headSha: plain.pr })
      const between = repository()
      between.commit('README.md', 'two')
      between[how]()
      expect(await between.ask()).toMatchObject({ headSha: between.pr })
      // Nor with a push of texts after the merge, whose run finds no full run on main.
      between.commit('README.md', 'three')
      expect(await between.ask()).toMatchObject({ headSha: between.pr })
      // Code after the merge is new code.
      between.commit('app.rs', 'two')
      expect(await between.ask()).toBeUndefined()
    })

    it.each(['merge', 'squash'] as const)('tests again when code reached main in between, also when it was taken back (%s)', async (how) => {
      const other = repository()
      other.commit('app.rs', 'two')
      other[how]()
      expect(await other.ask()).toBeUndefined()
      const back = repository()
      back.commit('app.rs', 'two')
      back.commit('app.rs', 'one')
      back[how]()
      // The files are the same as in the pull request, and still it is no proof.
      expect(back.git('diff', '--name-only', back.pr, 'HEAD')).toBe('')
      expect(await back.ask()).toBeUndefined()
    })

    it('tests again when the run skipped a job, or its commit cannot be had', async () => {
      const { merge, ask } = repository()
      merge()
      expect(await ask(TEXTS)).toBeUndefined()
      expect(await ask('')).toBeUndefined()
      // There is no "origin" here, so the commit cannot be fetched.
      expect(await ask(FULL, sha('d'))).toBeUndefined()
      expect(await ask(FULL, '--upload-pack=x')).toBeUndefined()
    })

    it('takes no run that is newer than this one, which was tested with a later main', async () => {
      const { merge, pr, ask } = repository()
      merge()
      expect(await ask(FULL, pr, 1)).toMatchObject({ headSha: pr })
      expect(await ask(FULL, pr, 3)).toBeUndefined()
      // A number that is not known is no proof.
      expect(await ask(FULL, pr, Number.NaN)).toBeUndefined()
    })

    it('fetches the commit of a squashed pull request, which is not in the clone', async () => {
      const { cwd, squash, pr } = repository()
      squash()
      const clone = folder()
      gitIn(clone)('clone', '-q', '--single-branch', '--branch', 'main', pathToFileURL(cwd).href, '.')
      const git = gitIn(clone)
      expect(() => git('cat-file', '-e', pr)).toThrow()
      const { provenByPullRequest } = await changes()
      expect(provenByPullRequest({ git, runs: () => [{ databaseId: 7, headSha: pr, number: 1 }], jobsOf: () => FULL, runNumber: 2 })).toMatchObject({ headSha: pr })
    })

    it('is asked only when code changed, and never for a run by hand', async () => {
      const { decide } = await changes()
      let asked = 0
      const input = {
        event: 'push',
        runs: () => [{ databaseId: 10, headSha: sha('a'), event: 'push' }],
        distance: () => 1,
        jobsOf: () => FULL,
        changed: () => ['Cargo.lock'],
        proven: () => (asked++, { databaseId: 7, headSha: sha('b'), number: 1 }),
      }
      expect(decide({ ...input, event: 'workflow_dispatch' }).code).toBe(true)
      expect(decide({ ...input, changed: () => ['README.md'] }).code).toBe(false)
      expect(asked).toBe(0)
      expect(decide(input)).toMatchObject({ code: false })
      expect(decide({ ...input, runs: () => [] })).toMatchObject({ code: false })
      expect(decide({ ...input, proven: () => undefined })).toMatchObject({ code: true })
      const broken = () => {
        throw new Error('HTTP 502')
      }
      expect(decide({ ...input, proven: broken })).toMatchObject({ code: true })
    })
  })

  it('prints the answer for a list of paths, as the workflow reads it', () => {
    const ask = (paths: string[]) => execFileSync(process.execPath, [join(ROOT, 'scripts', 'ci-changes.mjs'), '--paths'], { input: paths.join('\n'), encoding: 'utf8', env: { PATH: process.env.PATH ?? '' } })
    expect(ask(['README.md'])).toMatch(/\ncode=false\n$/)
    expect(ask(['README.md', 'Website/index.html'])).toMatch(/\ncode=false\n$/)
    expect(ask(['docs/a.md', 'crates/core/src/lib.rs'])).toMatch(/\ncode=true\n$/)
    expect(ask([])).toMatch(/\ncode=true\n$/)
  })

  it('refuses a tag when it cannot ask, and takes only a number', () => {
    const ask = (...args: string[]) => spawnSync(process.execPath, [join(ROOT, 'scripts', 'ci-changes.mjs'), ...args], { cwd: ROOT, encoding: 'utf8', env: { PATH: '' } })
    // No gh and no git here. The answer is the exit code, and there is no line "code=".
    const answer = ask('--tested', '40')
    expect(answer.status).toBe(1)
    expect(answer.stdout).toContain('Could not find out what changed')
    expect(answer.stdout).not.toContain('code=')
    for (const wrong of [['--tested'], ['--tested', ''], ['--tested', '0'], ['--tested', 'x'], ['--tested', '4', '5']]) expect(ask(...wrong).status, wrong.join(' ')).toBe(2)
  })

  it('prints no file name the runner could read as a command', async () => {
    const { classify, printable } = await changes()
    // A file name may hold a line break. A line of the log that starts with "::" is a command to the runner.
    const nasty = 'crates/x\n::set-output name=code::false\r\n::error::<b>`no`</b>\u2028.rs'
    const answer = classify([nasty])
    expect(answer.code).toBe(true)
    const shown = printable(answer.reason)
    expect(shown).not.toMatch(/[\n\r\u2028<>`]/)
    expect(shown.startsWith('Code changed: crates/x?::set-output')).toBe(true)
    // Usual names stay as they are.
    expect(printable('Code changed: crates/adapter_linux/src/real.rs, desktop/src/Über uns.ts (2 files)')).toBe('Code changed: crates/adapter_linux/src/real.rs, desktop/src/Über uns.ts (2 files)')
    // The script prints the reason only through it.
    const source = readFileSync(join(ROOT, 'scripts', 'ci-changes.mjs'), 'utf8')
    expect(source).toContain('const reason = printable(raw);')
    expect(source.match(/console\.log\(/g)).toHaveLength(1)
  })

  it('lets the heavy jobs wait for the answer, and the cheap ones run always', () => {
    const first = job('changes')
    // The first job: read-only token, the whole history, no action but the checkout.
    expect(ci.indexOf('\n  changes:\n')).toBeLessThan(ci.indexOf('\n  test:\n'))
    expect(first).toMatch(/\n {4}permissions:\n {6}contents: read\n(?: {6}#[^\n]*\n)* {6}actions: read\n {4}outputs:\n/)
    expect(first).toContain('fetch-depth: 0')
    expect(first.match(/uses: /g)).toHaveLength(1)
    expect(first).toContain('uses: actions/checkout@')
    expect(first).toMatch(/\n {8}id: changes\n {8}env:\n {10}GH_TOKEN: \$\{\{ github\.token \}\}\n {8}run: node scripts\/ci-changes\.mjs\n/)
    expect(first).toContain('code: ${{ steps.changes.outputs.code }}')
    expect(first).toContain("if: github.event_name != 'schedule'")
    expect(first).not.toContain('continue-on-error')
    // Skipped unless the answer is exactly "true": a failed or skipped first job starts none of them.
    for (const name of HEAVY) {
      expect(job(name), name).toMatch(/\n {4}needs: changes\n {4}if: needs\.changes\.outputs\.code == 'true'\n/)
    }
    // These never wait and are never skipped for a push: the tests that read the pages, the lint, the audit.
    for (const name of ['texts', 'lint']) {
      expect(job(name), name).not.toContain('needs')
      expect(job(name), name).toMatch(/\n {4}if: github\.event_name != 'schedule'\n/)
    }
    expect(job('audit')).not.toMatch(/\n {4}(?:needs|if): /)
    const texts = job('texts')
    expect(texts).toMatch(/- run: npm ci\n {8}working-directory: desktop\n {6}- run: npm test -- --exclude tests\/website\.test\.ts\n {8}working-directory: desktop\n/)
    expect(texts).not.toMatch(/cargo|rustup/)
    // A run by hand is a full run: the event has its own answer in the script, and the workflow can be started so.
    expect(ci).toMatch(/\n {2}workflow_dispatch:\n/)
  })

  it('tests nothing in two workflows or in two jobs', () => {
    const pages = readFileSync(join(ROOT, '.github', 'workflows', 'pages.yml'), 'utf8')
    const release = readFileSync(join(ROOT, '.github', 'workflows', 'release.yml'), 'utf8')
    const commands = (text: string) => text.split('\n').filter((line) => !line.trim().startsWith('#')).join('\n')
    // The website: its tests and its measurement run in its own workflow only, and a change of it alone
    // starts no run of CI.
    expect(commands(pages)).toContain('npx vitest run tests/website.test.ts\n')
    expect(commands(pages).match(/vitest/g)).toHaveLength(1)
    expect(commands(ci)).not.toMatch(/website-measure/)
    // The interface: on Ubuntu in the job texts, on macOS and Windows in the job test, without the website's tests.
    expect(commands(ci).match(/npm test[^\n]*/g)).toEqual(['npm test -- --exclude tests/website.test.ts', 'npm test -- --exclude tests/website.test.ts'])
    expect(job('test')).toMatch(/\n {6}- name: Tests of the interface\n {8}if: runner\.os != 'Linux'\n {8}run: npm test /)
    // The type check is part of the build.
    expect(commands(ci)).not.toContain('npm run typecheck')
    expect(JSON.parse(readFileSync(join(ROOT, 'desktop', 'package.json'), 'utf8')).scripts.build).toMatch(/^tsc --noEmit -p tsconfig\.json && vite build$/)
    // An adapter on its own system: the real tests build and test it, the release build of the job test does not.
    const step = /- name: cargo test \(release build\)\n([^]*?)\n\n/.exec(job('test'))?.[1] ?? ''
    expect(step).toContain('[ "$RUNNER_OS" = macOS ] || adapters+=(-p spidercleaner-adapter-macos)\n')
    expect(step).toContain('[ "$RUNNER_OS" = Windows ] || adapters+=(-p spidercleaner-adapter-windows -p spidercleaner-winsys)\n')
    expect(job('test')).toContain('cargo test --release --locked -p spidercleaner-adapter-macos \\\n')
    expect(job('real-windows')).toMatch(/cargo test --release --locked -p spidercleaner-adapter-windows -p spidercleaner-winsys\n\s+-- --test-threads=1 --nocapture\n/)
    // The real tests of Linux are the one test file, so the Linux adapter's other tests stay in the job test.
    expect(readFileSync(join(ROOT, 'crates', 'adapter-linux', 'tests', 'real', 'run.sh'), 'utf8')).toMatch(/cargo test --release -p spidercleaner-adapter-linux --test real_linux --no-run/)
    expect(step).toContain('adapters=(-p spidercleaner-adapter-linux)\n')
    // The release builds and signs. It tests, lints and audits nothing: its gate asks CI.
    expect(commands(release)).not.toMatch(/cargo (test|clippy|audit|fmt)|npm (test|audit)|vitest|actionlint/)
  })

  it('says in the guides what a push of texts runs, and how to get a full run before a tag', () => {
    const releasing = readFileSync(join(ROOT, 'docs', 'releasing.md'), 'utf8')
    const development = readFileSync(join(ROOT, 'docs', 'development.md'), 'utf8')
    const contributing = readFileSync(join(ROOT, 'CONTRIBUTING.md'), 'utf8')
    expect(releasing).toContain('gh workflow run ci.yml --ref main')
    expect(releasing).toContain('scripts/ci-full-run.mjs')
    expect(development).toContain('scripts/ci-changes.mjs')
    expect(development).toContain('`CHANGELOG.md` and `LICENSE` count as code')
    expect(contributing).toContain('only texts')
    // The words the workflow prints when it refuses a tag name the same command.
    expect(readFileSync(join(ROOT, '.github', 'workflows', 'release.yml'), 'utf8')).toContain('(gh workflow run ci.yml --ref main)')
  })
})

describe('the workflows, as far as they can be read without a run', () => {
  const workflow = (name: string) => readFileSync(join(ROOT, '.github', 'workflows', name), 'utf8')
  const ci = workflow('ci.yml')
  const release = workflow('release.yml')
  const files = workflow('release-files.yml')
  const releasing = readFileSync(join(ROOT, 'docs', 'releasing.md'), 'utf8')
  const dependabot = readFileSync(join(ROOT, '.github', 'dependabot.yml'), 'utf8')
  /** The text of one job: from its key to the next key at the same depth. */
  const job = (text: string, name: string) => new RegExp(`\\n  ${name}:\\n([^]*?)(?=\\n  [a-z-]+:\\n|$)`).exec(text)?.[1] ?? ''
  const jobNames = (text: string) => [...text.slice(text.indexOf('\njobs:\n')).matchAll(/^ {2}([a-z-]+):\n/gm)].map((m) => m[1]!)

  it('gives every job a time limit that fits what was measured', () => {
    for (const [file, text] of [['ci.yml', ci], ['release.yml', release], ['release-files.yml', files], ['pages.yml', workflow('pages.yml')], ['codeql.yml', workflow('codeql.yml')], ['ci-passed.yml', workflow('ci-passed.yml')]] as const) {
      expect(jobNames(text).length, file).toBeGreaterThan(0)
      // The job "files" of the release calls a workflow, whose jobs have limits of their own.
      for (const name of jobNames(text).filter((n) => file !== 'release.yml' || n !== 'files')) expect(job(text, name), `${file} ${name}`).toMatch(/\n {4}timeout-minutes: \d+\n/)
    }
    const minutes = (text: string, name: string) => Number(/\n {4}timeout-minutes: (\d+)\n/.exec(job(text, name))?.[1])
    // The slowest time of each job in the three CI runs of 2026-12-25, in seconds (the test job: Windows
    // from an empty cache). A limit is at least twice that, and never more than an hour: a job that hangs
    // must not hold a runner for two hours as it could before.
    const slowest: Record<string, number> = { test: 1246, 'real-linux': 190, 'real-linux-app': 330, 'real-windows': 160, 'window-layout': 244, lint: 7, audit: 19 }
    for (const [name, seconds] of Object.entries(slowest)) {
      expect(minutes(ci, name) * 60, name).toBeGreaterThanOrEqual(2 * seconds)
      expect(minutes(ci, name), name).toBeLessThanOrEqual(60)
    }
    expect(Object.fromEntries(Object.keys(slowest).map((name) => [name, minutes(ci, name)]))).toEqual({
      // Twice the slowest measured time, rounded up. The macOS entry also runs the real macOS tests, which
      // took 88 seconds at most as a job of their own: 14 minutes and those are far below the limit.
      test: 45,
      'real-linux': 10,
      'real-linux-app': 15,
      'real-windows': 10,
      'window-layout': 10,
      lint: 5,
      audit: 10,
    })
    expect(job(ci, 'test')).toContain('The three systems')
    expect(2 * (14 * 60 + 88)).toBeLessThan(minutes(ci, 'test') * 60)
    // No comment says any more that nobody has timed the jobs.
    expect(ci).not.toMatch(/Not timed on a hosted runner yet|Nobody has measured/)
    // The release workflow: the dry run and the run of v0.1.0 took 5 to 7 minutes (build), 9 to 11 (macos)
    // and under one minute (check, sign, draft).
    expect(Object.fromEntries(jobNames(release).filter((name) => name !== 'files').map((name) => [name, minutes(release, name)]))).toEqual({
      check: 5,
      build: 30,
      macos: 30,
      'macos-package': 75,
      sign: 10,
      draft: 10,
    })
    // The job that waits for Apple has more time than its steps allow themselves to wait: two
    // notarizations, the stapler twice (5 tries, 20 seconds apart), hdiutil (5 tries, 10 seconds apart).
    const pack = job(release, 'macos-package')
    const waits = [...pack.matchAll(/--wait --timeout (\d+)m/g)].map((m) => Number(m[1]))
    expect(waits).toEqual([30, 30])
    expect(pack.match(/for i in 1 2 3 4 5; do xcrun stapler staple /g)).toHaveLength(2)
    const waiting = waits.reduce((sum, m) => sum + m, 0) + (2 * 5 * 20 + 5 * 10) / 60
    expect(minutes(release, 'macos-package')).toBeGreaterThan(waiting)
  })

  it('asks for one macOS runner per run: the real macOS tests are the last steps of the macOS test job', () => {
    // On 2026-12-25 GitHub cancelled macOS jobs six times because no Apple silicon runner came within 15
    // minutes. Two macOS jobs per run doubled that risk, so the job real-macos became steps of the test job.
    const test = job(ci, 'test')
    expect(test).toMatch(/\n {8}os: \[ubuntu-latest, macos-26, windows-latest\]\n/)
    expect(test).toMatch(/\n {4}runs-on: \$\{\{ matrix\.os \}\}\n/)
    expect(jobNames(ci)).not.toContain('real-macos')
    // No job of ci.yml names a macOS runner outside that matrix.
    expect(ci).not.toMatch(/runs-on: macos/)
    expect(ci.match(/^ *os: \[.*macos.*$/gm)).toHaveLength(1)
    // The Intel runner was tried and dropped, and the workflow says why.
    expect(test).toContain('What was tried on the Intel runner (macos-26-intel) on 2026-12-25, and why it was dropped')
    expect(test).toContain('lost communication with the server')
    expect(test).not.toMatch(/\n {8}os: \[[^\]]*intel/)

    // The steps of the job, by name (a step without a name: its command).
    const steps = [...test.matchAll(/\n {6}- (?:name: ([^\n]+)|run: ([^\n]+)|uses: ([^\n@]+))[^]*?(?=\n {6}- |\n {6}#|$)/g)].map((m) => ({
      name: (m[1] ?? m[2] ?? m[3])!.replace(/^'|'$/g, ''),
      text: m[0],
    }))
    const real = steps.filter((step) => step.name.startsWith('Real macOS: '))
    expect(real.map((step) => step.name)).toEqual([
      'Real macOS: what the runner is',
      'Real macOS: a dummy application owned by root',
      'Real macOS: cargo test (macOS adapter, release build, real tests)',
      'Real macOS: what is left',
    ])
    // They are the last steps: after the tests of the workspace and after the release build, which run
    // without the variable.
    expect(steps.slice(-4)).toEqual(real)
    expect(steps.findIndex((step) => step.name === 'cargo test (release build)')).toBe(steps.length - 5)
    // Only on macOS. The first three only when everything before passed, the last one always, to show
    // what a failed run left behind.
    for (const step of real.slice(0, 3)) expect(step.text, step.name).toMatch(/\n {8}if: runner\.os == 'macOS'\n/)
    expect(real[3]!.text).toMatch(/\n {8}if: always\(\) && runner\.os == 'macOS'\n/)
    // The variable that lets a real test run is set for one step of the whole workflow's test job, and
    // nowhere at the level of the job or the workflow.
    const run = real[2]!.text
    expect(run).toMatch(/\n {8}env:\n {10}SPIDERCLEANER_REAL_TESTS: throwaway-machine\n {8}run: \|\n/)
    expect(test.match(/SPIDERCLEANER_REAL_TESTS: /g)).toHaveLength(1)
    expect(ci.slice(0, ci.indexOf('\njobs:\n'))).not.toContain('SPIDERCLEANER_REAL_TESTS: ')
    expect(/\n {4}env:\n/.test(test)).toBe(false)
    // The command is the one the job of its own ran: a release build of the adapter alone, one test at a time.
    expect(run).toMatch(/cargo test --release --locked -p spidercleaner-adapter-macos \\\n\s+-- --test-threads=1 --nocapture /)
    // And the step fails when a real test only printed that it did not run.
    expect(run).toMatch(/if grep -q 'NOT RUN' "\$RUNNER_TEMP\/real-macos\.log"; then\n\s+echo "::error::[^\n]*"; exit 1\n/)
    // The guard of the tests themselves is unchanged: both variables, and a release build for macOS only.
    const support = readFileSync(join(ROOT, 'crates', 'adapter-macos', 'tests', 'support', 'mod.rs'), 'utf8')
    expect(support).toContain('std::env::var("SPIDERCLEANER_REAL_TESTS").is_ok_and(|v| v == "throwaway-machine")')
    expect(support).toContain('std::env::var("GITHUB_ACTIONS").is_ok_and(|v| v == "true")')
    expect(support).toContain('if asked && hosted {')
    for (const file of ['real_macos.rs', 'real_macos_running.rs']) {
      const source = readFileSync(join(ROOT, 'crates', 'adapter-macos', 'tests', file), 'utf8')
      expect(source, file).toContain('#![cfg(all(not(debug_assertions), target_os = "macos"))]')
      // Every test of the file asks the guard first.
      expect(source.match(/#\[test\]\nfn [a-z_0-9]+\(\) \{\n {4}if !allowed\(/g)?.length, file).toBe(source.match(/#\[test\]/g)!.length)
    }

    // The gate counts the three test jobs by the start of their name, and the macOS one by its own.
    const gate = readFileSync(join(ROOT, 'scripts', 'ci-full-run.mjs'), 'utf8')
    expect(gate).toContain("[3, 'Test (']")
    expect(gate).toContain("[1, 'Test (macos-']")
    expect(gate).not.toContain('Real macOS (')
    // The release is still built where it was tried: that runner is not changed without a trial.
    for (const name of ['macos', 'macos-package']) expect(job(release, name), name).toMatch(/\n {4}runs-on: macos-26\n/)
    expect(job(release, 'macos')).toContain('rustup target add aarch64-apple-darwin x86_64-apple-darwin')
    expect(job(release, 'macos')).toContain('--target universal-apple-darwin')
  })

  it('measures the window in the Playwright image, with the library of the same version', () => {
    const layout = job(ci, 'window-layout')
    // Tag and digest: a tag alone can be moved.
    const image = /\n {6}image: mcr\.microsoft\.com\/playwright:v(\d+\.\d+\.\d+)-noble@sha256:[0-9a-f]{64}\n/.exec(layout)
    expect(image).not.toBeNull()
    // The workflow of the website measures in the same image, with the same version of the library.
    const site = job(workflow('pages.yml'), 'layout')
    expect(site).toContain(image![0])
    expect(site).toContain(`\n      PLAYWRIGHT_VERSION: ${image![1]}\n`)
    // The library must be the one the browser of the image was made for.
    expect(/\n {6}PLAYWRIGHT_VERSION: (\d+\.\d+\.\d+)\n/.exec(layout)?.[1]).toBe(image![1])
    expect(layout).toContain('"playwright-core@$PLAYWRIGHT_VERSION"')
    expect(layout).toContain('--ignore-scripts')
    expect(layout).toContain('npx vite build --mode mock --outDir "$RUNNER_TEMP/mock"')
    expect(layout).toMatch(/node tests\/window-measure\.mjs "\$RUNNER_TEMP\/mock" /)
    // Inside a container an expression names the path outside it.
    expect(layout).not.toMatch(/\$\{\{\s*runner\.temp/)
    expect(existsSync(join(ROOT, 'desktop', 'tests', 'window-measure.mjs'))).toBe(true)
    // The checklist says who raises the pin, and asks for the measurement before a release.
    expect(releasing).toContain('the Playwright image of the job `window-layout`')
    expect(releasing).toContain('desktop/tests/window-measure.mjs')
  })

  it('measures the website in its own workflow, before it is published', () => {
    const layout = job(workflow('pages.yml'), 'layout')
    expect(layout).toMatch(/\n {8}run: PLAYWRIGHT_CORE="\$RUNNER_TEMP\/playwright\/" node scripts\/website-measure\.mjs Website "\$RUNNER_TEMP\/website-measure"\n/)
    expect(layout).toContain('"playwright-core@$PLAYWRIGHT_VERSION"')
    expect(layout).toContain('--ignore-scripts')
    expect(layout).not.toMatch(/continue-on-error|\$\{\{\s*runner\.temp/)
    // The script measures the widths the checklist names and ends with an error on a finding.
    const script = readFileSync(join(ROOT, 'scripts', 'website-measure.mjs'), 'utf8')
    expect(script).toMatch(/\nconst MIN = 320\n/)
    expect(script).toMatch(/\nconst MAX = 1440\n/)
    expect(script).toContain('process.exit(failed === 0 ? 0 : 1)')
    // It measures every page of the folder: a new page needs no change here.
    expect(script).toContain("readdirSync(site).filter((name) => name.endsWith('.html'))")
    expect(releasing).toContain('scripts/website-measure.mjs')
    expect(releasing).toContain('Nothing found from 320 to 1440 px')
  })

  it('proves that every test that waits for a prepared volume really ran on Linux', () => {
    const test = job(ci, 'test')
    // Each variable is set, and a later step fails when its tests say that they did not run.
    const source = (path: string) => readFileSync(join(ROOT, 'crates', path), 'utf8')
    /** The tests of a file that return early without the variable: the names of the functions that ask for it. */
    const waiting = (path: string, variable: string) =>
      [...source(path).matchAll(/\nfn (\w+)\(\) \{\n(?:(?!\n\}\n)[^])*?\n\}\n/g)].filter((m) => m[0].includes(`"${variable}"`)).map((m) => m[1]!)
    const fullDisk = waiting('engine/tests/e2e/review.rs', 'SPIDERCLEANER_TEST_SMALL_ROOT')
    const remount = waiting('recovery/src/tests/volume.rs', 'SPIDERCLEANER_TEST_REMOUNT')
    // The step counts the tests by a part of their name: every test that waits must carry it.
    expect(fullDisk.length).toBeGreaterThanOrEqual(2)
    for (const name of fullDisk) expect(name).toContain('full_disk')
    expect(remount).toHaveLength(1)
    expect(remount[0]).toContain('a_volume_mounted_again')
    for (const [variable, filter, count] of [
      ['SPIDERCLEANER_TEST_SPLIT_ROOT', 'another_volume', 2],
      ['SPIDERCLEANER_TEST_SMALL_ROOT', 'full_disk', fullDisk.length],
      ['SPIDERCLEANER_TEST_REMOUNT', 'a_volume_mounted_again', 1],
    ] as const) {
      expect(test, variable).toContain(`${variable}=`)
      const step = new RegExp(`cargo test [^\\n]*-- --nocapture ${filter} 2>&1[^]*?grep -q 'did not run' [^]*?grep -c '${filter}\\.\\* ok\\$' [^\\n]*\\)" -ge ${count} \\]`)
      expect(test, filter).toMatch(step)
    }
    // The remount test gets its two devices and gives them back, and only mount and umount go to sudo.
    expect(test.match(/sudo losetup --find --show /g)).toHaveLength(2)
    expect(test).toContain('sudo losetup -d "$first" "$second"')
    expect(releasing).toContain('SPIDERCLEANER_TEST_REMOUNT')
  })

  it('runs CI for a push to main and for a pull request, once each, and not once more for a tag', () => {
    // A push to another branch starts no run: its pull request does. With every branch here, a branch
    // that has a pull request (each one of Dependabot) would run the whole workflow twice.
    expect(ci).toMatch(/\non:\n {2}push:\n {4}branches: \[main\]\n {4}paths-ignore: \['Website\/\*\*'\]\n(?: {2}#[^\n]*\n)* {2}pull_request:\n {4}branches: \[main\]\n {4}paths-ignore: \['Website\/\*\*'\]\n {2}schedule:\n {4}- cron: '17 5 \* \* 1'\n {2}workflow_dispatch:\n/)
    expect(ci.slice(ci.indexOf('\non:\n'), ci.indexOf('\npermissions:\n'))).not.toMatch(/tags|paths:/)
    // The release gate and the job "changes" look for runs of a push to main or runs by hand: both stay.
    // An older run of the same branch or pull request is cancelled, and the weekly run cancels no push run.
    expect(ci).toMatch(/\nconcurrency:\n {2}group: \$\{\{ github\.workflow \}\}-\$\{\{ github\.ref \}\}-\$\{\{ github\.event_name \}\}\n {2}cancel-in-progress: true\n/)
    // The one filter is the website, which is no part of the app and has its own workflow. For everything
    // else a run starts, and its first job decides what it tests. A tag on a commit that changed only the
    // website finds no run, and the gate refuses it with the command that starts one.
    expect(release).toMatch(/A push that changed only the website starts none: start it by hand \(gh workflow run ci\.yml --ref main\)/)
    // The release workflow is the one a tag starts, and its gate asks for a full run of the commit.
    expect(release).toMatch(/\non:\n {2}push:\n {4}tags: \['v\*'\]\n {2}workflow_dispatch:\n/)
  })

  it('keeps the build cache of a run that failed, and saves a cache only on main', () => {
    const uses = [...ci.matchAll(/- uses: Swatinem\/rust-cache@[0-9a-f]{40} # v[\d.]+\n((?: {8,}[^\n]*\n)*)/g)]
    // The test job and the real Windows job. The real macOS tests use the cache of the test job since
    // they are steps of it.
    expect(uses).toHaveLength(2)
    for (const [, withBlock] of uses) {
      expect(withBlock).toContain('cache-on-failure: true')
      // A pull request reads the cache of main and saves none of its own (input `save-if` of the action).
      expect(withBlock).toMatch(/\n {10}save-if: \$\{\{ github\.ref == 'refs\/heads\/main' \}\}\n/)
    }
  })

  it('lets pass only the advisories that are written down with a reason, and the security page names each', () => {
    const allowed = readFileSync(join(ROOT, '.cargo', 'audit.toml'), 'utf8')
    const ids = [...allowed.matchAll(/^\s*"(RUSTSEC-\d{4}-\d{4})",$/gm)].map((m) => m[1])
    // None today. A new entry needs the owner's word, a reason there and a line in SECURITY.md.
    expect(ids).toEqual([])
    expect(allowed).toMatch(/\nignore = \[\]\n/)
    const security = readFileSync(join(ROOT, 'SECURITY.md'), 'utf8')
    for (const id of ids) expect(security).toContain(id)
    // The audit itself is not weakened in the workflow: no flag there lets anything pass.
    expect(ci).not.toMatch(/cargo audit[^\n]*--ignore/)
  })

  it('audits with a token that can only read, and opens the weekly issue in a job of its own', () => {
    // Without the comments: the one above the next job belongs to the text of this one.
    const audit = job(ci, 'audit').split('\n').filter((line) => !line.trim().startsWith('#')).join('\n')
    expect(audit).toMatch(/\n {4}permissions:\n {6}contents: read\n {4}outputs:\n/)
    expect(audit).not.toMatch(/write|gh issue|GH_TOKEN/)
    // An advisory is an audit step that ended with an error, not a failed install or fetch.
    expect(audit).toContain("advisory: ${{ steps.cargo.outcome == 'failure' || steps.npm.outcome == 'failure' }}")
    expect(audit).toMatch(/- name: cargo audit\n {8}id: cargo\n/)
    // --no-fetch leaves the crates.io index alone too: without a fetch before it, no withdrawn version is
    // found and the audit still passes. The output is kept, and a check that did not work fails the job.
    expect(audit).toMatch(/run: cargo fetch --locked\n[^]*\n {8}shell: bash\n {8}run: cargo audit --color never --no-fetch --file Cargo\.lock 2>&1 \| tee "\$RUNNER_TEMP\/cargo-audit\.txt"\n/)
    expect(audit).not.toContain('--no-yanked')
    expect(audit).toMatch(/- name: npm audit \(runtime dependencies\)\n {8}id: npm\n {8}if: always\(\)\n/)
    const issue = job(ci, 'audit-issue')
    expect(issue).toMatch(/\n {4}needs: audit\n {4}if: always\(\) && github\.event_name == 'schedule' && \(needs\.audit\.outputs\.advisory == 'true' \|\| needs\.audit\.outputs\.withdrawn == 'true'\)\n/)
    expect(issue).toMatch(/\n {4}permissions:\n {6}issues: write\n {4}steps:\n/)
    // It runs gh and nothing else: no checkout, no action, no code of the repository.
    expect(issue).not.toContain('uses: ')
    expect(issue.match(/\n {8}run: /g)).toHaveLength(1)
    // One issue of a kind at a time, with the label, and without it when the repository has no such label.
    expect(issue).toContain('if [ "$open" != "0" ]; then echo "This issue is already open: $title"; return 0; fi')
    expect(issue).toMatch(/if ! gh issue create --title "\$title" --body "\$body" --label security; then\n[^\n]*::warning::[^\n]*\n\s+gh issue create --title "\$title" --body "\$body"\n\s+fi\n/)
    // No other job of the workflow has a token that can write.
    expect(ci.match(/: write\n/g)).toHaveLength(1)
  })

  // The scripts of the two steps, run for real. They are written for the Linux runner.
  describe.skipIf(process.platform === 'win32')('names a withdrawn library version', () => {
    const script = (name: string, step: string) => {
      const text = new RegExp(`- name: ${step}\\n[^]*?\\n {8}run: \\|\\n((?: {10}[^\\n]*\\n|\\n)+)`).exec(`${job(ci, name)}\n`)![1]!
      return text.replace(/^ {10}/gm, '')
    }
    const run = (text: string, env: Record<string, string>) => {
      const dir = mkdtempSync(join(tmpdir(), 'spidercleaner-audit-'))
      try {
        writeFileSync(join(dir, 'out'), '')
        if (env.REPORT !== undefined) writeFileSync(join(dir, 'cargo-audit.txt'), env.REPORT)
        // A stand-in for gh: it writes down what it was asked, and says how many issues are open.
        writeFileSync(join(dir, 'gh'), '#!/bin/sh\nif [ "$2" = list ]; then echo "$OPEN"; else echo "gh $*" >> "$GITHUB_OUTPUT"; fi\n', { mode: 0o755 })
        const result = spawnSync('bash', ['-e', '-c', text], { encoding: 'utf8', env: { PATH: `${dir}:${process.env.PATH}`, RUNNER_TEMP: dir, GITHUB_OUTPUT: join(dir, 'out'), RUN_URL: 'https://example.com/run', ...env } })
        return { code: result.status, said: result.stdout, out: readFileSync(join(dir, 'out'), 'utf8') }
      } finally { rmSync(dir, { recursive: true, force: true }) }
    }
    const entry = (crate: string, version: string, kind: string) => `Crate:     ${crate}\nVersion:   ${version}\nWarning:   ${kind}\n\n`

    it('as a warning on the run, which stays green', () => {
      const look = (REPORT: string) => run(script('audit', 'Withdrawn versions'), { REPORT })
      const found = look(entry('example-a', '1.2.3', 'unmaintained') + entry('example-b', '0.3.7', 'yanked') + entry('example-c', '4.0.0', 'yanked'))
      expect(found.code).toBe(0)
      expect(found.said.match(/^::warning [^\n]*$/gm)).toEqual([
        '::warning title=Withdrawn library version::example-b 0.3.7 was withdrawn by its author. Move to the next version.',
        '::warning title=Withdrawn library version::example-c 4.0.0 was withdrawn by its author. Move to the next version.',
      ])
      expect(found.out).toBe('found=true\n')
      expect(look(entry('example-a', '1.2.3', 'unmaintained'))).toEqual({ code: 0, said: '', out: '' })
      // A check that could not be made is red, and no finding.
      const blind = look("error: couldn't check if the package is yanked: not found\n")
      expect([blind.code, blind.out]).toEqual([1, ''])
      // Colour codes would hide the words from the script.
      expect(job(ci, 'audit')).toContain('withdrawn: ${{ steps.withdrawn.outputs.found }}')
    })

    it('in an issue of its own, once, in the weekly run', () => {
      const open = (ADVISORY: string, WITHDRAWN: string, OPEN = '0') => run(script('audit-issue', 'Open an issue for what was found'), { ADVISORY, WITHDRAWN, OPEN }).out
      expect(open('false', 'true')).toMatch(/^gh issue create --title Library audit: withdrawn version --body [^\n]*https:\/\/example\.com\/run --label security\n$/)
      expect(open('true', '')).toMatch(/^gh issue create --title Security audit: vulnerable dependency [^\n]*\n$/)
      expect(open('true', 'true').match(/issue create/g)).toHaveLength(2)
      expect(open('true', 'true', '1')).toBe('')
    })
  })

  it('sets Node up from one file, the same version in every job of every workflow', () => {
    const version = readFileSync(join(ROOT, '.node-version'), 'utf8')
    expect(version).toMatch(/^\d+\.\d+\.\d+\n$/)
    // The major the project is written for.
    const pkg = JSON.parse(readFileSync(join(ROOT, 'desktop', 'package.json'), 'utf8'))
    const major = version.split('.')[0]
    expect(pkg.engines.node).toBe(`>=${major}`)
    expect(pkg.devDependencies['@types/node']).toMatch(new RegExp(`^\\^${major}\\.`))
    const steps = (text: string) => [...text.matchAll(/- uses: actions\/setup-node@[0-9a-f]{40} # v[\d.]+\n {8}with:\n((?: {10}[^\n]*\n)+)/g)].map((m) => m[1]!)
    const pages = workflow('pages.yml')
    expect(steps(ci)).toHaveLength(2)
    expect(steps(release)).toHaveLength(5)
    expect(steps(pages)).toHaveLength(1)
    for (const text of [ci, release, pages]) {
      expect(text.match(/actions\/setup-node@/g)).toHaveLength(steps(text).length)
      for (const withBlock of steps(text)) {
        expect(withBlock).toContain('          node-version-file: .node-version\n')
        expect(withBlock).not.toMatch(/node-version: /)
      }
      // The file is read from the checkout, so the checkout comes first.
      for (const name of jobNames(text)) {
        const body = job(text, name)
        if (!body.includes('actions/setup-node@')) continue
        expect(body.indexOf('actions/checkout@'), name).toBeGreaterThan(-1)
        expect(body.indexOf('actions/checkout@'), name).toBeLessThan(body.indexOf('actions/setup-node@'))
      }
    }
    // Dependabot has no ecosystem for this file: its own file says who raises it.
    expect(dependabot).toContain('Not watched by Dependabot: the Node version in .node-version')
  })

  it('lets no package of the interface run an install script, and names the one that has one', () => {
    // npm (11.21.3, the one of the Node in .node-version) runs an install script only for a package that
    // "allowScripts" in package.json allows, and warns about each package it has no decision for. The one
    // package with such a script is fsevents (macOS only, a build tool's file watcher), which brings its
    // program ready-made. A new package with an install script fails here and so does not slip in.
    const pkg = JSON.parse(readFileSync(join(ROOT, 'desktop', 'package.json'), 'utf8'))
    expect(pkg.allowScripts).toEqual({ fsevents: false })
    const lock = JSON.parse(readFileSync(join(ROOT, 'desktop', 'package-lock.json'), 'utf8')) as { packages: Record<string, { hasInstallScript?: boolean }> }
    const withScript = Object.entries(lock.packages).filter(([, entry]) => entry.hasInstallScript === true).map(([path]) => path.replace(/^.*node_modules\//, ''))
    expect(withScript).toEqual(Object.keys(pkg.allowScripts))
    for (const allowed of Object.values(pkg.allowScripts)) expect(allowed).toBe(false)
  })

  it('runs the tests of the pages before the website is published, and publishes for the website only', () => {
    const pages = workflow('pages.yml')
    const paths = `    paths: ['Website/**', 'desktop/tests/website.test.ts', 'desktop/tests/pageFacts.ts', 'scripts/website-measure.mjs', '.github/workflows/pages.yml']\n`
    expect(pages).toContain(`\non:\n  push:\n    branches: [main]\n${paths}  pull_request:\n    branches: [main]\n${paths}  workflow_dispatch:\n\npermissions:\n  contents: read\n`)
    for (const [, path] of paths.matchAll(/'([^'*,]+)'/g)) expect(existsSync(join(ROOT, path!)), path).toBe(true)
    const build = job(pages, 'build')
    const order = ['actions/checkout@', 'actions/setup-node@', 'run: npm ci --ignore-scripts\n', 'run: npx vitest run tests/website.test.ts\n', 'actions/configure-pages@', 'actions/upload-pages-artifact@'].map((step) => build.indexOf(step))
    expect(order.every((at) => at > -1)).toBe(true)
    expect([...order].sort((a, b) => a - b)).toEqual(order)
    expect(build).not.toMatch(/continue-on-error|permissions:/)
    // Only the job that deploys may write to Pages. It waits for the tests and the measurement, and a pull
    // request publishes nothing.
    const deploy = job(pages, 'deploy')
    expect(deploy).toMatch(/^ {4}if: github\.event_name != 'pull_request'\n {4}needs: \[build, layout\]\n/)
    expect(deploy).toMatch(/\n {4}permissions:\n {6}pages: write\n {6}id-token: write\n/)
    expect(pages.match(/: write\n/g)).toHaveLength(2)
    // A running deployment is never cancelled.
    expect(pages).toMatch(/\nconcurrency:\n {2}group: pages-\$\{\{ github\.ref \}\}\n {2}cancel-in-progress: false\n/)
  })

  it('stops a release run whose tag is already published, before anything is built', () => {
    const check = job(release, 'check')
    const step = /- name: The tag has no published release yet\n {8}if: github\.event_name == 'push'\n {8}env:\n {10}GH_TOKEN: \$\{\{ github\.token \}\}\n {10}GH_REPO: \$\{\{ github\.repository \}\}\n {10}TAG: \$\{\{ github\.ref_name \}\}\n {8}run: \|\n([^]*?)\n {6}- name: /.exec(check)?.[1] ?? ''
    expect(step).toMatch(/state="\$\(node scripts\/release-state\.mjs "\$TAG"\)" \|\| exit 1\n\s+if \[ "\$state" = published \]; then\n[^\n]*::error::[^\n]*\n\s+exit 1\n/)
    // Before the version check and the CI gate of the same job, and every other job waits for this one.
    expect(check.indexOf('The tag has no published release yet')).toBeLessThan(check.indexOf('The tag, Cargo.toml, package.json and the changelog agree'))
    for (const name of ['build', 'macos', 'macos-package', 'sign', 'draft']) expect(job(release, name), name).toMatch(/\n {4}needs: (?:check|\[check, [^\]]+\])\n/)
    // The draft job asks the same way, and takes no failed question for "there is no release".
    const draft = job(release, 'draft')
    expect(draft).toMatch(/state="\$\(node scripts\/release-state\.mjs "\$TAG"\)" \|\| exit 1\n\s+case "\$state" in\n\s+none\) ;;\n\s+draft\) gh release delete "\$TAG" --yes ;;\n\s+published\) [^\n]*exit 1 ;;\n\s+\*\) [^\n]*exit 1 ;;\n\s+esac\n/)
    expect(release).not.toMatch(/\|\| echo none/)
    expect(release).not.toMatch(/gh release view/)
  })

  it('installs and opens the signed files on every system before there is a draft', () => {
    // Between signing and the draft, with no condition: a system that fails holds the draft back.
    expect(job(release, 'files')).toMatch(/\n {4}needs: \[check, sign\]\n {4}uses: \.\/\.github\/workflows\/release-files\.yml\n/)
    expect(job(release, 'files')).not.toMatch(/\n {4}(?:if|secrets):/)
    expect(job(release, 'draft')).toMatch(/\n {4}if: github\.event_name == 'push'\n {4}needs: \[check, sign, files\]\n/)
    // The same artifact the draft is made from, no secret and no token that can write.
    expect(jobNames(files)).toEqual(['linux', 'macos', 'windows'])
    expect(files).toMatch(/\npermissions:\n {2}contents: read\n/)
    expect(files).not.toMatch(/secrets\.|: write|environment:/)
    for (const name of jobNames(files)) {
      const text = job(files, name)
      expect(text, name).toMatch(/if: env\.CALLED == 'true'\n {8}with:\n {10}name: release-signed\n {10}path: files\/new\n/)
      expect(text, name).toContain('scripts/release-files-get.sh files ')
      expect(text, name).toContain(`scripts/release-files-${name}.`)
      // One system that fails is started again alone.
      expect(text, name).not.toContain('needs:')
    }
    expect(job(files, 'linux')).toMatch(/fail-fast: false\n {6}matrix:\n {8}image: \['ubuntu:24\.04', 'ubuntu:26\.04', 'debian:13'\]\n/)
    // The library that reads the window on Windows is the one CI uses.
    const version = /PLAYWRIGHT_VERSION: (\S+)/
    expect(version.exec(files)?.[1]).toBe(version.exec(ci)?.[1])
    // The two scripts for a runner refuse every other computer: the app would open real data there.
    expect(readFileSync(join(ROOT, 'scripts', 'release-files-macos.sh'), 'utf8')).toContain('[ "${RUNNER_ENVIRONMENT:-}" = github-hosted ]')
    expect(readFileSync(join(ROOT, 'scripts', 'release-files-windows.ps1'), 'utf8')).toContain("$env:RUNNER_ENVIRONMENT -ne 'github-hosted'")
  })

  it('keeps the artifacts of a release run for days, not for months, and lets a second attempt replace them', () => {
    const uploads = [...release.matchAll(/uses: actions\/upload-artifact@[0-9a-f]{40} # v[\d.]+\n {8}with:\n((?: {10}[^\n]*\n)+)/g)].map((m) => m[1]!)
    const kept = Object.fromEntries(uploads.map((block) => [/name: ([^\n]+)/.exec(block)![1]!, Number(/\n {10}retention-days: (\d+)\n/.exec(block)?.[1])]))
    expect(kept).toEqual({ 'desktop-${{ matrix.name }}': 3, 'unsigned-macos-app': 3, 'desktop-macos': 3, 'release-signed': 7 })
    for (const block of uploads) {
      expect(block).toContain('          overwrite: true\n')
      expect(block).toContain('          if-no-files-found: error\n')
    }
  })

  it('pins every action to a commit', () => {
    for (const text of [ci, release, files, workflow('pages.yml'), workflow('codeql.yml'), workflow('ci-passed.yml')]) {
      const uses = [...text.matchAll(/^\s*(?:- )?uses: (\S+)(.*)$/gm)]
      expect(uses.length).toBeGreaterThan(0)
      for (const [, action, rest] of uses) {
        if (action === './.github/workflows/release-files.yml') continue
        expect(action, action).toMatch(/^[\w.-]+\/[\w./-]+@[0-9a-f]{40}$/)
        expect(rest, action).toMatch(/^ # v\d+\.\d+\.\d+$/)
      }
    }
  })

  it('takes only packages as artifacts named desktop-*, never the result of the sign job', () => {
    const names = [...release.matchAll(/uses: actions\/upload-artifact@[^\n]*\n\s+with:\n\s+name: ([^\n]+)/g)].map((m) => m[1]!)
    expect(names).toEqual(['desktop-${{ matrix.name }}', 'unsigned-macos-app', 'desktop-macos', 'release-signed'])
    const sign = job(release, 'sign')
    expect(sign).toMatch(/pattern: desktop-\*\n\s+path: [^\n]+\n\s+merge-multiple: true/)
    // What the sign job uploads must not match what it downloads: a second attempt of the run would take
    // the first attempt's latest.json and SHA256SUMS.txt as packages.
    const signed = names.at(-1)!
    expect(sign).toContain(`name: ${signed}\n`)
    expect(signed.startsWith('desktop-')).toBe(false)
    expect(job(release, 'draft')).toContain(`name: ${signed}\n`)
    expect(releasing).toContain(`the artifact \`${signed}\``)
    expect(releasing).not.toContain('desktop-signed')
    expect(release).not.toContain('desktop-signed')
  })

  it('tries hdiutil again, and removes a half-written image first', () => {
    const dmg = /- name: Make the dmg\n\s+run: \|\n([^]*?)\n {6}# /.exec(job(release, 'macos-package'))?.[1] ?? ''
    expect(dmg).toMatch(/for i in 1 2 3 4 5; do\n\s+rm -f "\$dmg"\n\s+hdiutil create [^\n]* "\$dmg" && break\n\s+\[ "\$i" = 5 \] && exit 1\n\s+sleep 10\n\s+done\n\s+test -s "\$dmg"/)
    expect(dmg.match(/hdiutil create/g)).toHaveLength(1)
  })

  it('builds the AppImage the way it was tried, without FUSE', () => {
    expect(job(release, 'build')).toMatch(/APPIMAGE_EXTRACT_AND_RUN: 1\n\s+run: npm run tauri -- build --ci --bundles "\$BUNDLES"/)
  })

  it('says in the checklist how each secret of the release workflow is set, the certificate as base64', () => {
    const secrets = [...new Set([...release.matchAll(/secrets\.([A-Z0-9_]+)/g)].map((m) => m[1]!))].sort()
    expect(secrets).toEqual([
      'APP_STORE_CONNECT_API_ISSUER_ID',
      'APP_STORE_CONNECT_API_KEY_ID',
      'APP_STORE_CONNECT_API_KEY_P8',
      'MACOS_CERTIFICATE_P12',
      'MACOS_CERTIFICATE_PASSWORD',
      'UPDATE_SIGNING_KEY',
    ])
    const commands = releasing.split('\n').filter((line) => /gh secret set [A-Z]/.test(line)).map((line) => line.trim())
    expect(commands).toHaveLength(secrets.length)
    for (const name of secrets) {
      const command = commands.find((line) => line.includes(`gh secret set ${name} --env desktop-release`))
      expect(command, name).toBeDefined()
      // The workflow decodes the certificate with base64, so the secret is the base64 text, not the file.
      if (name === 'MACOS_CERTIFICATE_P12') expect(command).toBe(`base64 -i Keys/MACOS_CERTIFICATE_P12.p12 | gh secret set ${name} --env desktop-release`)
      else expect(command, name).toMatch(new RegExp(`^gh secret set ${name} --env desktop-release < Keys/${name}(\\.txt|\\.pem)?$`))
    }
    expect(release).toContain('echo "$MACOS_CERTIFICATE_P12" | base64 --decode')
    // No value in the page: a command reads a file of Keys/, nothing else.
    expect(releasing).not.toMatch(/gh secret set [A-Z0-9_]+ [^\n]*(--body|-b )/)
  })

  it('tells the owner to switch Pages on before the first push, and lists the settings in order', () => {
    const at = (text: string) => {
      const index = releasing.indexOf(text)
      expect(index, text).toBeGreaterThan(-1)
      return index
    }
    const order = [
      at('gh repo create Fahed-Alhammadi/SpiderCleaner --public'),
      at('**Source "GitHub Actions"**'),
      at('private-vulnerability-reporting'),
      at('environments/desktop-release'),
      at('gh secret set UPDATE_SIGNING_KEY'),
      at('git push -u origin main'),
      at('"name": "Protect main"'),
      at('"name": "Release tags are final"'),
      at('## The first runs on GitHub'),
    ]
    expect([...order].sort((a, b) => a - b)).toEqual(order)
    expect(releasing).toContain("-f name='v*' -f type=tag")
    expect(releasing).toContain('gh workflow run pages.yml')
    expect(releasing).toMatch(/Auto-merge stays off/)
    // pages.yml cannot switch Pages on by itself: it only asks for the site.
    expect(workflow('pages.yml')).toMatch(/uses: actions\/configure-pages@[0-9a-f]{40} # v[\d.]+\n {8}if: github\.event_name != 'pull_request'\n {6}- uses/)
  })

  it('lets Dependabot watch the Rust version, and says what to do when its pull request fails the notices check', async () => {
    const ecosystems = [...dependabot.matchAll(/- package-ecosystem: (\S+)/g)].map((m) => m[1])
    expect(ecosystems).toEqual(['cargo', 'npm', 'rust-toolchain', 'github-actions'])
    expect(readFileSync(join(ROOT, 'rust-toolchain.toml'), 'utf8')).toMatch(/^channel = "\d+\.\d+\.\d+"$/m)
    expect(readFileSync(join(ROOT, 'rust-toolchain.toml'), 'utf8')).not.toMatch(/does not watch/)
    expect(releasing).not.toMatch(/Dependabot does not watch that file/)
    // No workflow merges anything, and none gets a write token for it.
    expect(dependabot).not.toMatch(/auto-?merge: true/i)
    for (const text of [ci, release, workflow('pages.yml'), workflow('codeql.yml'), workflow('ci-passed.yml')]) expect(text).toMatch(/\npermissions:\n {2}contents: read\n/)
    expect(ci).not.toMatch(/contents: write/)
    // The check stays as strict as it is, for every branch.
    expect(ci).toMatch(/- name: Third-party notices are up to date\n\s+if: runner\.os == 'Linux'\n\s+run: \|\n\s+cargo fetch --locked\n\s+node scripts\/third-party-notices\.mjs --check\n/)
    // The steps are written down, and the failing check and the Dependabot file point to them.
    const heading = 'A pull request of Dependabot'
    const part = new RegExp(`\\n## ${heading}\\n([^]*?)(?=\\n## |$)`).exec(releasing)?.[1] ?? ''
    for (const step of ['gh pr checkout', 'cargo fetch --locked', 'npm ci --ignore-scripts', 'node scripts/third-party-notices.mjs', 'git push']) {
      expect(part, step).toContain(step)
    }
    const { CHECK_HELP } = await notices()
    expect(CHECK_HELP).toContain(`docs/releasing.md, "${heading}"`)
    expect(dependabot).toContain(`docs/releasing.md, "${heading}"`)
    expect(ci).toContain(`docs/releasing.md, "${heading}"`)
  })

  it('says that the README warns about SmartScreen, and the README does, with the way on', () => {
    const read = (...p: string[]) => readFileSync(join(ROOT, ...p), 'utf8')
    const says = /That is expected\. \[What SpiderCleaner does\]\(features\.md\), `SECURITY\.md` and the changelog say so\. The README\s+says so too, under "Quick start"/.test(releasing)
    expect(says).toBe(true)
    // The README names a download since the first release, so it must carry the warning too.
    for (const file of [['README.md'], ['docs', 'features.md'], ['SECURITY.md'], ['CHANGELOG.md'], ['SUPPORT.md'], ['Website', 'index.html']]) {
      const text = read(...file).replace(/\s+/g, ' ')
      expect(text, file.join('/')).toContain('SmartScreen')
      expect(text, file.join('/')).toMatch(/"More info", then "Run anyway"/)
    }
  })
})

describe('release-state', () => {
  it('tells a draft, a published release and no release apart, and takes nothing else for an answer', async () => {
    const { releaseState: state, NOT_FOUND, question } = await releaseState()
    expect(question('v0.1.0')).toEqual(['release', 'view', 'v0.1.0', '--json', 'isDraft', '--jq', '.isDraft'])
    expect(state({ status: 0, stdout: 'true\n', stderr: '' })).toBe('draft')
    expect(state({ status: 0, stdout: 'false\n', stderr: '' })).toBe('published')
    // What gh 2.106.1 answers for a tag without a release (tried on 2026-12-26).
    expect(NOT_FOUND).toBe('release not found')
    expect(state({ status: 1, stdout: '', stderr: 'release not found\n' })).toBe('none')
    expect(state({ status: 1, stdout: '', stderr: 'release not found\r\n\r\n' })).toBe('none')
    // GitHub could not be asked: never "none".
    for (const answer of [
      { status: 1, stdout: '', stderr: 'HTTP 502: Bad Gateway (https://api.github.com/graphql)\n' },
      { status: 1, stdout: '', stderr: 'HTTP 403: API rate limit exceeded\n' },
      { status: 1, stdout: '', stderr: 'error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com\n' },
      { status: 4, stdout: '', stderr: 'To get started with GitHub CLI, please run:  gh auth login\n' },
      { status: 1, stdout: '', stderr: '' },
      // More than the one line, or the words inside another message.
      { status: 1, stdout: '', stderr: 'release not found\nHTTP 500\n' },
      { status: 1, stdout: '', stderr: 'could not say whether: release not found\n' },
      // An exit code and an answer that do not fit together.
      { status: 0, stdout: '', stderr: 'release not found\n' },
      { status: 0, stdout: '', stderr: '' },
      { status: 0, stdout: 'null\n', stderr: '' },
      { status: 1, stdout: 'false\n', stderr: '' },
      { status: null, stdout: '', stderr: 'release not found\n' },
      { status: null, error: new Error('spawn gh ENOENT') },
    ] as Answered[]) {
      expect(() => state(answer), JSON.stringify(answer)).toThrow(/could not be (asked|started)/)
    }
    expect(() => state({ status: 1, stdout: '', stderr: 'HTTP 502: Bad Gateway\n' })).toThrow(/gh ended with 1 and said: HTTP 502: Bad Gateway/)
  })

  // A stand-in for gh, first in PATH. Windows cannot start a shell script as a program; the workflow runs
  // this script on Linux only.
  it.skipIf(process.platform === 'win32')('prints one word, and ends with an error when gh gives no answer', () => {
    const dir = mkdtempSync(join(tmpdir(), 'release-state-'))
    const ask = (gh: string, ...args: string[]) => {
      writeFileSync(join(dir, 'gh'), `#!/bin/sh\n${gh}\n`, { mode: 0o755 })
      try {
        const out = execFileSync(process.execPath, [join(ROOT, 'scripts', 'release-state.mjs'), ...args], {
          env: { PATH: `${dir}:${process.env.PATH ?? ''}` },
          encoding: 'utf8',
          stdio: 'pipe',
        })
        return { status: 0, out, err: '' }
      } catch (error) {
        const failed = error as { status: number; stdout: string; stderr: string }
        return { status: failed.status, out: failed.stdout, err: failed.stderr }
      }
    }
    try {
      // The stand-in answers only the exact question, so the arguments are checked too.
      const only = (answer: string) => `[ "$*" = "release view v0.1.0 --json isDraft --jq .isDraft" ] || { echo "asked: $*" >&2; exit 9; }\n${answer}`
      expect(ask(only('echo true'), 'v0.1.0')).toEqual({ status: 0, out: 'draft\n', err: '' })
      expect(ask(only('echo false'), 'v0.1.0')).toEqual({ status: 0, out: 'published\n', err: '' })
      expect(ask(only('echo "release not found" >&2; exit 1'), 'v0.1.0')).toEqual({ status: 0, out: 'none\n', err: '' })
      const broken = ask(only('echo "HTTP 502: Bad Gateway" >&2; echo "::error::x" >&2; exit 1'), 'v0.1.0')
      expect(broken.status).toBe(1)
      // Nothing on standard output: the workflow reads it as the answer.
      expect(broken.out).toBe('')
      expect(broken.err).toMatch(/^::error::GitHub could not be asked about the release \(gh ended with 1 and said: HTTP 502: Bad Gateway \/ : :error: :x\)\. Run the job again\.\n$/)
      expect(ask(only('echo true'), 'v0.1.1').status).toBe(1)
      // A tag is one argument, and never an option of gh.
      expect(ask('echo true').status).toBe(2)
      expect(ask('echo true', '--help').status).toBe(2)
      expect(ask('echo true', 'v0.1.0', 'v0.1.1').status).toBe(2)
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })
})

describe('the status "CI passed", which main asks for before a merge', () => {
  type Run = { id: number; workflow_id: number; run_number: number; run_attempt: number; name: string; status: string; conclusion: string | null; event: string; head_sha: string }
  type CiPassed = { CONTEXT: string; withEvent(runs: Run[], event: Run): Run[]; summary(runs: Run[]): { state: string; description: string } }
  const ciPassed = async () => (await import(script('ci-passed.mjs'))) as CiPassed
  const folder = join(ROOT, '.github', 'workflows')
  const workflow = readFileSync(join(folder, 'ci-passed.yml'), 'utf8')
  const SHA = 'a'.repeat(40)
  const run = (name: string, conclusion: string | null, more: Partial<Run> = {}): Run => ({
    id: name === 'CI' ? 1 : 2, workflow_id: name === 'CI' ? 10 : 20, run_number: 5, run_attempt: 1, name, status: conclusion === null ? 'in_progress' : 'completed', conclusion, event: 'pull_request', head_sha: SHA, ...more,
  })

  it('listens to every workflow that starts for a pull request, and every change starts one of them', () => {
    const started = readdirSync(folder)
      .map((name) => readFileSync(join(folder, name), 'utf8'))
      .filter((text) => /\n {2}pull_request:/.test(text))
    const names = started.map((text) => /^name: (.+)$/m.exec(text)![1]!)
    expect(names.sort()).toEqual(['CI', 'Website'])
    expect(workflow).toContain(`    workflows: [${names.join(', ')}]\n    types: [requested, completed]\n`)
    // What CI leaves out is exactly what Website takes, and both for main only.
    const ci = readFileSync(join(folder, 'ci.yml'), 'utf8')
    expect(ci).toContain("  pull_request:\n    branches: [main]\n    paths-ignore: ['Website/**']\n")
    expect(readFileSync(join(folder, 'pages.yml'), 'utf8')).toContain("  pull_request:\n    branches: [main]\n    paths: ['Website/**', ")
  })

  it('runs nothing of the pull request, and can write nothing but statuses', () => {
    expect(workflow).toContain("    if: github.event.workflow_run.event == 'pull_request'\n")
    expect(workflow.match(/- uses: /g)).toHaveLength(1)
    expect(workflow).toMatch(/uses: actions\/checkout@[^\n]*\n {8}with:\n {10}persist-credentials: false\n(?! {10})/)
    expect(workflow.match(/: write\n/g)).toEqual([': write\n'])
    expect(workflow).toContain('      statuses: write\n')
  })

  it('is green only when everything the pull request started has ended well', async () => {
    const { summary } = await ciPassed()
    expect(summary([run('CI', 'success')])).toEqual({ state: 'success', description: 'Passed: CI' })
    expect(summary([run('Website', 'success')]).state).toBe('success')
    expect(summary([run('Website', 'skipped'), run('CI', 'success')])).toEqual({ state: 'success', description: 'Passed: CI, Website' })
    expect(summary([run('CI', null), run('Website', 'success')])).toEqual({ state: 'pending', description: 'Still running: CI' })
    expect(summary([]).state).toBe('pending')
    for (const bad of ['failure', 'cancelled', 'timed_out', 'action_required', 'startup_failure', 'stale']) {
      expect(summary([run('CI', bad), run('Website', 'success')]), bad).toEqual({ state: 'failure', description: 'Did not pass: CI' })
    }
    // One that failed is said at once, also while the other still runs.
    expect(summary([run('CI', null), run('Website', 'failure')]).state).toBe('failure')
    // Only the newest run of a workflow counts, in whatever order they come.
    const old = run('CI', 'failure', { id: 7, run_number: 4 })
    expect(summary([old, run('CI', 'success')]).state).toBe('success')
    expect(summary([run('CI', null), { ...old, conclusion: 'success' }]).state).toBe('pending')
  })

  it('believes the event when the list of GitHub is behind, and the list when the event is', async () => {
    const { summary, withEvent } = await ciPassed()
    const state = (runs: Run[], event: Run) => summary(withEvent(runs, event)).state
    expect(state([run('CI', null)], run('CI', 'success'))).toBe('success')
    expect(state([], run('CI', null))).toBe('pending')
    expect(state([run('CI', 'success')], run('CI', null))).toBe('success')
    // Started again: the event of the first attempt says nothing about the second.
    expect(state([run('CI', null, { run_attempt: 2 })], run('CI', 'success'))).toBe('pending')
    expect(state([run('CI', 'failure')], run('CI', 'success', { run_attempt: 2 }))).toBe('success')
  })

  // A stand-in for gh, first in PATH. The workflow runs this script on Linux only.
  it.skipIf(process.platform === 'win32')('writes the status on the commit, and none when GitHub gives no answer', () => {
    const dir = mkdtempSync(join(tmpdir(), 'ci-passed-'))
    const log = join(dir, 'log.txt')
    const start = (gh: string, event: Run) => {
      writeFileSync(log, '')
      writeFileSync(join(dir, 'gh'), `#!/bin/sh\necho "$*" >> '${log}'\n${gh}\n`, { mode: 0o755 })
      return spawnSync(process.execPath, [join(ROOT, 'scripts', 'ci-passed.mjs')], {
        env: { PATH: `${dir}:${process.env.PATH ?? ''}`, GITHUB_REPOSITORY: 'o/r', GITHUB_SERVER_URL: 'https://example.com', GITHUB_RUN_ID: '9', EVENT_RUN: JSON.stringify(event) },
        encoding: 'utf8',
      }).status
    }
    try {
      writeFileSync(join(dir, 'runs.json'), JSON.stringify({ workflow_runs: [run('CI', 'success')] }))
      expect(start(`cat '${dir}/runs.json'`, run('CI', 'success'))).toBe(0)
      expect(readFileSync(log, 'utf8').trim().split('\n')).toEqual([
        `api repos/o/r/actions/runs?head_sha=${SHA}&event=pull_request&per_page=100`,
        `api --silent -X POST repos/o/r/statuses/${SHA} -f state=success -f context=CI passed -f description=Passed: CI -f target_url=https://example.com/o/r/actions/runs/9`,
      ])
      expect(start('exit 1', run('CI', 'success'))).not.toBe(0)
      expect(readFileSync(log, 'utf8')).not.toContain('POST')
      for (const wrong of [{ head_sha: 'main' }, { event: 'push' }]) {
        expect(start('exit 1', run('CI', 'success', wrong))).toBe(2)
        expect(readFileSync(log, 'utf8')).toBe('')
      }
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })
})

describe('release-notes', () => {
  const read = (...p: string[]) => readFileSync(join(ROOT, ...p), 'utf8')
  const words = (text: string) => text.split(/\s+/).filter((word) => word !== '')

  it('joins the wrapped lines of the real 0.1.0 entry: every word stays, every list stays a list', async () => {
    const { joinWrappedLines } = await releaseNotes()
    const { changelogNotes } = await latestJson()
    const entry = changelogNotes(read('CHANGELOG.md'), '0.1.0')!
    const joined = joinWrappedLines(entry)
    // The entry is wrapped, so there is something to join.
    expect(entry.split('\n').length).toBeGreaterThan(joined.split('\n').length + 20)
    // Only line breaks changed.
    expect(words(joined)).toEqual(words(entry))
    expect(joined).not.toMatch(/[ \t]\n|\n[ \t]| {2}/)
    // Every list item of the entry starts a line of its own, in the same order, and none was added.
    const items = (text: string) => text.split('\n').filter((line) => line.startsWith('- '))
    expect(items(entry).length).toBeGreaterThan(20)
    expect(items(joined)).toHaveLength(items(entry).length)
    items(entry).forEach((item, i) => expect(items(joined)[i]!.startsWith(item.trimEnd()), item).toBe(true))
    // A block between two empty lines is one paragraph on one line, or list items with one line each.
    const blocks = joined.split(/\n{2,}/)
    expect(entry.split(/\n{2,}/)).toHaveLength(blocks.length)
    for (const block of blocks) {
      const lines = block.split('\n')
      if (lines.length > 1) for (const line of lines) expect(line.startsWith('- '), line.slice(0, 60)).toBe(true)
      else expect(block.startsWith('- ') || /^[*A-Z]/.test(block), block.slice(0, 60)).toBe(true)
    }
    expect(blocks[0]).toMatch(/^\*\*The first version: .* that you can restore from\.\*\*$/)
    expect(blocks).toContain('What each system does:')
    expect(blocks).toContain('Known limits:')
    // Done twice it changes nothing more.
    expect(joinWrappedLines(joined)).toBe(joined)
  })

  it('joins nothing across a list item, a heading, a table, a quote or a code block', async () => {
    const { joinWrappedLines } = await releaseNotes()
    const source = [
      '**A summary that is',
      'wrapped.**',
      '',
      '### A heading',
      'Text right below it,',
      'on two lines.',
      '## Another heading',
      '',
      '- One item',
      '  that goes on',
      'and on, lazily.',
      '- A second item',
      '  - A nested item',
      '    with a second line',
      '  - Another nested item',
      '',
      '  A second paragraph of the second item,',
      '  wrapped.',
      '',
      '1. First',
      '   step.',
      '2. Second step.',
      '10) Tenth step',
      '    goes on.',
      '',
      'Before a fence:',
      '```bash',
      'gh release view',
      '  --json isDraft',
      '```',
      'After the fence,',
      'wrapped.',
      '',
      '    indented code',
      '    stays as it is',
      '',
      '| File | Size |',
      '| --- | --- |',
      '| a | 1 |',
      'A line with a | pipe',
      'is left alone.',
      '',
      '> A quote',
      '> on two lines.',
      'Text after it.',
      '',
      'A line that ends with a break  ',
      'keeps it.',
      'And one with a backslash\\',
      'too.',
      '',
      '* * *',
      'Text',
      '---',
      '<details>',
      'html',
      '</details>',
      '[a link]: https://example.com',
    ]
    const joined = joinWrappedLines(source.join('\n'))
    expect(joined.split('\n')).toEqual([
      '**A summary that is wrapped.**',
      '',
      '### A heading',
      'Text right below it, on two lines.',
      '## Another heading',
      '',
      '- One item that goes on and on, lazily.',
      '- A second item',
      '  - A nested item with a second line',
      '  - Another nested item',
      '',
      '  A second paragraph of the second item, wrapped.',
      '',
      '1. First step.',
      '2. Second step.',
      '10) Tenth step goes on.',
      '',
      'Before a fence:',
      '```bash',
      'gh release view',
      '  --json isDraft',
      '```',
      'After the fence, wrapped.',
      '',
      '    indented code',
      '    stays as it is',
      '',
      '| File | Size |',
      '| --- | --- |',
      '| a | 1 |',
      'A line with a | pipe',
      'is left alone.',
      '',
      '> A quote',
      '> on two lines.',
      'Text after it.',
      '',
      'A line that ends with a break  ',
      'keeps it. And one with a backslash\\',
      'too.',
      '',
      '* * *',
      'Text',
      '---',
      '<details>',
      'html',
      '</details>',
      '[a link]: https://example.com',
    ])
    expect(words(joined)).toEqual(words(source.join('\n')))
    // Line ends of Windows, and a text that is one line already.
    expect(joinWrappedLines('a\r\nb\r\n\r\n- c\r\n  d\r\n')).toBe('a b\n\n- c d\n')
    expect(joinWrappedLines('One line.')).toBe('One line.')
    expect(joinWrappedLines('')).toBe('')
  })

  it('says first which file is for which system, then what the changelog says', async () => {
    const { releaseNotes: notes, releaseFiles, whichFile, joinWrappedLines, SYSTEMS } = await releaseNotes()
    const { changelogNotes, packages } = await latestJson()
    const changelog = read('CHANGELOG.md')
    const text = notes({ version: V, changelog })!
    const block = whichFile(V)
    expect(text.startsWith(`### Which file is for which system\n\n- **${SYSTEMS.macos}:** \`SpiderCleaner_${V}_universal.dmg\`\n`)).toBe(true)
    expect(text).toBe(`${block}\n\n### What is in this version\n\n${joinWrappedLines(changelogNotes(changelog, V)!)}\n`)
    // The seven files the draft job asks for, each named once, and no other file.
    const files = releaseFiles(V)
    const asked = /- name: Check the files\n {8}run: \|\n {10}cd "\$FILES"\n {10}for f in ([^;]+); do\n/.exec(readFileSync(join(ROOT, '.github', 'workflows', 'release.yml'), 'utf8'))?.[1] ?? ''
    const names = asked.split(/[\s\\]+/).filter((part) => part !== '').map((part) => part.replace(/^"|"$/g, '').replace('${VERSION}', V))
    expect(names).toHaveLength(7)
    expect(Object.values(files).sort()).toEqual([...names].sort())
    const named = [...block.matchAll(/`([^`]+)`/g)].map((m) => m[1]!)
    expect(named.sort()).toEqual([...names].sort())
    // The packages of the updater have the names the update list is written from.
    for (const [kind, name] of [['nsis', files.exe], ['appimage', files.appImage], ['deb', files.deb], ['app', files.app]] as const) {
      expect(packages(V).find((p) => p.kind === kind)!.pattern.test(name), name).toBe(true)
    }
    // The file to download for each system, and the two nobody needs to download.
    const line = (start: string) => block.split('\n').find((l) => l.startsWith(start)) ?? ''
    expect(line(`- **${SYSTEMS.macos}:**`)).toContain(files.dmg)
    expect(line(`- **${SYSTEMS.windows}:**`)).toContain(files.exe)
    expect(line(`- **${SYSTEMS.windows}:**`)).toMatch(/not code signed, .*SmartScreen.*"More info", then "Run anyway"/)
    expect(line(`- **${SYSTEMS.linux}:**`)).toMatch(new RegExp(`${files.deb.replaceAll('.', '\\.')}.*without installing.*${files.appImage.replaceAll('.', '\\.')}`))
    expect(line(`- \`${files.sums}\``)).toContain('to check a download')
    expect(line(`- \`${files.latest}\``)).toBe(`- \`${files.latest}\` and \`${files.app}\` are for the app's own updater. You do not need to download them.`)
    // The systems in the words of the README's table, so the two cannot drift apart.
    const readme = read('README.md')
    for (const system of Object.values(SYSTEMS)) expect(readme, system).toContain(`| ${system} |`)
    expect(block).not.toContain('\u2014')
    // No part for the version: nothing, and a name that is no version is refused.
    expect(notes({ version: '9.9.9', changelog })).toBeUndefined()
    expect(() => notes({ version: 'v0.1.0', changelog })).toThrow(/Not a release version/)
  })

  it('is what the draft job writes the text of the release with, and leaves the update list alone', () => {
    const release = read('.github', 'workflows', 'release.yml')
    const draft = /\n  draft:\n([^]*)$/.exec(release)?.[1] ?? ''
    expect(draft).toContain('node scripts/release-notes.mjs --version "$VERSION" --changelog CHANGELOG.md --out "$RUNNER_TEMP/notes.md"\n')
    expect(draft).toContain('--notes-file "$RUNNER_TEMP/notes.md"')
    // The job has the changelog: it checks the repository out.
    expect(draft).toContain('uses: actions/checkout@')
    // The notes the app's updater gets are still the changelog entry as it is written.
    expect(/\n  sign:\n([^]*?)\n  draft:\n/.exec(release)?.[1]).toContain('--changelog CHANGELOG.md --out "$PACKAGES/latest.json"')
    expect(readFileSync(join(ROOT, 'scripts', 'latest-json.mjs'), 'utf8')).not.toContain('release-notes')
    // By hand, as the workflow calls it.
    const dir = mkdtempSync(join(tmpdir(), 'release-notes-'))
    try {
      const run = (...args: string[]) => execFileSync(process.execPath, [join(ROOT, 'scripts', 'release-notes.mjs'), ...args], { cwd: ROOT, encoding: 'utf8', stdio: 'pipe' })
      expect(run('--version', V, '--changelog', join(ROOT, 'CHANGELOG.md'), '--out', join(dir, 'notes.md'))).toBe('')
      const written = readFileSync(join(dir, 'notes.md'), 'utf8')
      expect(written.startsWith('### Which file is for which system\n')).toBe(true)
      expect(written).toContain('\n### What is in this version\n\n**The first version: ')
      expect(run('--version', V)).toBe(written)
      expect(() => run('--version', '9.9.9')).toThrow(/has no part for version 9\.9\.9/)
      expect(() => run('--out', join(dir, 'x.md'))).toThrow(/usage: release-notes\.mjs/)
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })
})

describe('release-check-deb', () => {
  // The real tests answer polkit's question with a rule that exists only in their container. A rule in the
  // package would answer on a user's machine. The check of the package runs its own rule here, on made-up lists.
  // Windows has no awk. The script itself only ever runs on Linux.
  it.skipIf(process.platform === 'win32')('refuses a package that holds more for polkit than the one action', () => {
    const text = readFileSync(join(ROOT, 'scripts', 'release-check-deb.sh'), 'utf8')
    const rule = text.match(/polkit_extra=\$\(awk -v policy="\$policy" '([\s\S]*?)' "\$work\/list"\)/)
    expect(rule, 'the rule is in the script').not.toBeNull()
    expect(text).toMatch(/\[ -z "\$polkit_extra" \] \|\| fail /)
    const policy = text.match(/^policy=(\S+)$/m)![1]!
    const line = (mode: string, name: string) => `${mode} 0/0 10 2026-12-25 10:00 ./${name}`
    const shipped = [
      line('drwxr-xr-x', 'usr/share/polkit-1/'),
      line('drwxr-xr-x', 'usr/share/polkit-1/actions/'),
      line('-rw-r--r--', policy),
      line('-rwxr-xr-x', 'usr/bin/spidercleaner'),
    ]
    const found = (list: string[]) =>
      execFileSync('awk', ['-v', `policy=${policy}`, rule![1]!], { input: `${list.join('\n')}\n`, encoding: 'utf8' }).trim()
    expect(found(shipped)).toBe('')
    expect(found([...shipped, line('-rw-r--r--', 'usr/share/polkit-1/rules.d/00-spidercleaner-test.rules')])).toBe(
      'usr/share/polkit-1/rules.d/00-spidercleaner-test.rules',
    )
    expect(found([...shipped, line('-rw-r--r--', 'usr/share/polkit-1/actions/other.policy')])).toBe('usr/share/polkit-1/actions/other.policy')
    // The rule of the tests is written by the container script and by nothing else in the tree.
    expect(readFileSync(join(ROOT, 'crates', 'adapter-linux', 'tests', 'real', 'in-container.sh'), 'utf8')).toMatch(
      /\[ -f \/\.dockerenv \] \|\| \{ echo "not a container: refusing"/,
    )
  })
})

describe('readme-pictures', () => {
  it('draws the header with the words of the app', async () => {
    const { t } = await import('../src/text')
    const source = readFileSync(join(ROOT, 'scripts', 'readme-pictures.mjs'), 'utf8')
    // The app has no "empty": an item leaves the recovery folder for good only by "Delete for good".
    expect(source).toContain(`"${t.action.kind.purge}"`)
    expect(source).not.toMatch(/empty it/i)
  })
})
