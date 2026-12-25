// @vitest-environment node
// The public pages: README, changelog, guides and the website. Each test holds a fact that was wrong on one
// of these pages once (the audit of 2026-12-25) and would be easy to get wrong again. They read files only.
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..')
const read = (...p: string[]) => readFileSync(join(ROOT, ...p), 'utf8')
/** Running text on one line, so that a line break in a sentence does not hide it. */
const flat = (text: string) => text.replace(/\s+/g, ' ')

const GUIDES = ['architecture', 'development', 'features', 'how-it-works', 'safety', 'testing-on-macos'].map((n) => ['docs', `${n}.md`])
const PAGES = [['README.md'], ['CHANGELOG.md'], ['CONTRIBUTING.md'], ['SUPPORT.md'], ['SECURITY.md'], ['desktop', 'README.md'], ...GUIDES]

describe('what the pages say about updates', () => {
  it('no page says that updates could not be tried', () => {
    for (const page of PAGES) {
      const text = flat(read(...page))
      expect(text, page.join('/')).not.toMatch(/could not be tested before a second version/i)
      expect(text, page.join('/')).not.toMatch(/needs two releases/i)
      expect(text, page.join('/')).not.toMatch(/can be tested only with the second release/i)
    }
  })

  it('the changelog, the features and the app guide say what was tried and what was not', () => {
    for (const page of [['CHANGELOG.md'], ['docs', 'features.md'], ['desktop', 'README.md']]) {
      const text = flat(read(...page))
      expect(text, page.join('/')).toMatch(/trial builds/)
      expect(text, page.join('/')).toMatch(/throwaway key/)
      expect(text, page.join('/')).toMatch(/0\.1\.0 updated itself to 0\.1\.1/)
      // What is open is named: the project's key and macOS.
      expect(text, page.join('/')).toMatch(/project's (own )?key/)
      expect(text, page.join('/')).toMatch(/Not tried( yet)?: .{0,200}macOS/)
    }
  })

  it('the time limits in the guides are the ones of the updater', () => {
    const rust = read('desktop', 'src-tauri', 'src', 'updater.rs')
    const limits = /pub const LIMITS: Limits = Limits \{([^}]+)\}/.exec(rust)?.[1] ?? ''
    expect(limits).toMatch(/check: Duration::from_secs\(30\)/)
    expect(limits).toMatch(/stall: Duration::from_secs\(60\)/)
    expect(limits).toMatch(/download: Duration::from_secs\(2 \* 60 \* 60\)/)
    const architecture = flat(read('docs', 'architecture.md'))
    expect(architecture).toMatch(/the whole check 30 seconds, reaching the server 30 seconds, the longest silence of a server 60 seconds, the whole download 2 hours/)
    expect(flat(read('docs', 'features.md'))).toMatch(/ends after 30 seconds, a download after a minute without a byte, or after two hours/)
  })
})

describe('what the pages say about decisions and the state of the project', () => {
  it('the architecture does not call a decided thing open', () => {
    const text = flat(read('docs', 'architecture.md'))
    expect(text).not.toMatch(/has not given his final yes/)
    expect(text).not.toMatch(/not approved as the brand colours yet/)
    expect(text).not.toMatch(/needs his yes/)
    expect(text).toMatch(/approved as the brand colours on 2026-12-25/)
    expect(text).toMatch(/It is on, and it stays on\./)
    // The same decision in the release checklist, and the constant itself.
    expect(flat(read('docs', 'releasing.md'))).toMatch(/the icon and the palette are approved, the exact-identifier rule stays on/)
    expect(read('crates', 'core', 'src', 'exact_id.rs')).toMatch(/pub const EXACT_ID_CLEANUP_ON_REAL_ROOTS: bool = true;/)
  })

  it('no page of these says who may not do something by the word "Agents"', () => {
    for (const page of PAGES) expect(read(...page), page.join('/')).not.toMatch(/\bAgents (never|must|may)\b/)
    expect(read('docs', 'releasing.md')).not.toMatch(/\bAgents (never|must|may)\b/)
  })

  it('CONTRIBUTING does not put one system first', () => {
    const text = flat(read('CONTRIBUTING.md'))
    expect(text).not.toMatch(/macOS comes first/)
    expect(text).toMatch(/\*\*One app for three systems\.\*\* A Tauri 2 app with a Rust core and a React interface\./)
  })

  it('the sentence for an App Store application is the one of the window', () => {
    const sentence = /'app-store': '([^']+)'/.exec(read('desktop', 'src', 'text.ts'))?.[1]
    expect(sentence).toBeTruthy()
    expect(flat(read('docs', 'architecture.md'))).toContain(`"${sentence}"`)
    for (const page of PAGES) expect(read(...page), page.join('/')).not.toMatch(/Remove it in Launchpad/)
  })

  it('the tools of the Linux adapter are named as the code has them', () => {
    const ports = read('crates', 'adapter-linux', 'src', 'ports.rs')
    const tools = [...ports.matchAll(/PathBuf::from\("\/usr\/bin\/([a-z-]+)"\)/g)].map((m) => m[1])
    expect(tools).toEqual(['dpkg-query', 'apt-get', 'dpkg', 'flatpak', 'snap', 'pkexec'])
    const text = flat(read('docs', 'architecture.md'))
    expect(text).toContain('`ToolPaths::standard()` is `/usr/bin/dpkg-query`, `apt-get`, `dpkg`, `flatpak`, `snap`, `pkexec`.')
    // The one changing command is dpkg, never apt.
    expect(text).not.toMatch(/`\/usr\/bin\/pkexec \/usr\/bin\/apt-get -y/)
    expect(text).not.toMatch(/polkit also uses it for "not allowed"/)
  })

  it('the size of the reserve file is the one of the code', () => {
    expect(read('crates', 'recovery', 'src', 'recovery.rs')).toMatch(/pub const RESERVE_BYTES: u64 = 1024 \* 1024;/)
    for (const page of [['docs', 'safety.md'], ['docs', 'architecture.md']]) expect(read(...page), page.join('/')).toContain('1,048,576 bytes')
    for (const page of [['CHANGELOG.md'], ['docs', 'features.md'], ['docs', 'how-it-works.md'], ['SUPPORT.md']]) {
      expect(flat(read(...page)), page.join('/')).toMatch(/`reserve`/)
      expect(flat(read(...page)), page.join('/')).toMatch(/1 MiB/)
    }
  })
})

describe('the development guide', () => {
  it('names what a development run leaves on each of the three systems', () => {
    const text = read('docs', 'development.md')
    const table = text.slice(text.indexOf('A development run leaves these behind'), text.indexOf('## Test it'))
    expect(table).toMatch(/^\| macOS \| /m)
    expect(table).toMatch(/^\| Linux \| /m)
    expect(table).toMatch(/^\| Windows \| `%APPDATA%\\io\.spidercleaner\.desktop\.dev` .*`%LOCALAPPDATA%\\io\.spidercleaner\.desktop\.dev`/m)
    // The identifier in the table is the one a development run really has.
    expect(read('desktop', 'src-tauri', 'tauri.dev.conf.json')).toContain('"identifier": "io.spidercleaner.desktop.dev"')
  })
})

describe('the icon script', () => {
  it('points to nothing that is not published', () => {
    const ignored = read('.gitignore').split('\n').map((l) => l.trim())
    expect(ignored).toContain('/assets/brand/README.md')
    expect(ignored).toContain('/assets/icon.png')
    const script = read('assets', 'brand', 'tools', 'build_icons.py')
    const head = script.slice(0, script.indexOf('import sys'))
    expect(head).not.toMatch(/README/)
    expect(flat(head)).toMatch(/It is not part of the repository/)
    expect(head).toMatch(/Pillow \d+\.\d+\.\d+/)
    expect(head).toMatch(/NumPy \d+\.\d+\.\d+/)
    expect(head).toMatch(/SciPy \d+\.\d+\.\d+/)
  })
})

describe('the website', () => {
  const html = read('Website', 'index.html')
  const css = read('Website', 'style.css')

  it('says about Windows what the README says: MSI products too', () => {
    expect(read('README.md')).toMatch(/and MSI products/)
    const windows = /<h3>Windows<\/h3>\s*<p>([^<]+)<\/p>/.exec(html)?.[1] ?? ''
    expect(windows).toMatch(/or Windows Installer for an MSI product/)
  })

  it('hides the extra links of the header before they can break into lines', () => {
    // Measured in Chromium: the brand and the five links need about 720 px in one row.
    const rule = /@media \(max-width: (\d+(?:\.\d+)?)rem\) \{\s*\.site-header nav a\.opt \{ display: none; \}/.exec(css)
    expect(rule, 'the rule that hides a.opt').toBeTruthy()
    expect(Number(rule?.[1]) * 16).toBeGreaterThanOrEqual(720)
    // And a link or the brand never breaks inside itself.
    expect(/\.site-header nav a \{[^}]*white-space: nowrap;/.test(css)).toBe(true)
    expect(/\.brand \{[^}]*white-space: nowrap;/.test(css)).toBe(true)
    for (const page of ['index.html', 'privacy.html']) {
      const nav = /<nav aria-label="Main">([\s\S]*?)<\/nav>/.exec(read('Website', page))?.[1] ?? ''
      const links = [...nav.matchAll(/<a class="([a-z]+)"/g)].map((m) => m[1])
      // Every link but the one to the repository can be hidden.
      expect(links.filter((c) => c !== 'opt'), page).toEqual(['repo'])
    }
  })

  it('keeps the table a table for a screen reader when the rows become blocks', () => {
    const table = /<table[\s\S]*?<\/table>/.exec(html)?.[0] ?? ''
    expect(table).toMatch(/^<table role="table" /)
    expect(table.match(/<thead role="rowgroup">|<tbody role="rowgroup">/g)).toHaveLength(2)
    const rows = table.match(/<tr[^>]*>/g) ?? []
    expect(rows.length).toBe(6)
    for (const row of rows) expect(row).toBe('<tr role="row">')
    const heads = [...table.matchAll(/<th scope="col" role="columnheader">([^<]+)<\/th>/g)].map((m) => m[1])
    expect(heads).toEqual(['Group', 'What it is', 'In the review'])
    expect(table.match(/<th scope="row" role="rowheader">/g)).toHaveLength(5)
    expect(table.match(/<th /g)).toHaveLength(8)
    // Every cell has its role and carries the name of its column, which the narrow layout shows.
    const cells = [...table.matchAll(/<td([^>]*)>/g)].map((m) => m[1])
    expect(cells).toHaveLength(10)
    cells.forEach((attributes, i) => {
      expect(attributes).toContain('role="cell"')
      expect(attributes).toContain(`data-label="${heads[1 + (i % 2)]}"`)
    })
    expect(css).toMatch(/td\[data-label\]::before \{[^}]*content: attr\(data-label\);[^}]*content: attr\(data-label\) \/ "";/)
    expect(css).not.toMatch(/the column names move into the cells\. \*\//)
  })
})
