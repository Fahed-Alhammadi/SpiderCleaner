// @vitest-environment node
/** Rules of the web UI that hold for every file: the wording, the one place for colours, no inline style. */
import { readdirSync, readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { t } from '../src/text'

const SRC = new URL('../src/', import.meta.url)
function files(dir: URL): URL[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) =>
    entry.isDirectory() ? files(new URL(`${entry.name}/`, dir)) : [new URL(entry.name, dir)],
  )
}
const sources = files(SRC).filter((file) => /\.(ts|tsx|css)$/.test(file.pathname))
const read = (file: URL) => readFileSync(file, 'utf8')

function texts(value: unknown): string[] {
  if (typeof value === 'string') return [value]
  if (typeof value === 'function') return texts((value as (...args: unknown[]) => unknown)(2, 3, 'x'))
  if (value && typeof value === 'object') return Object.values(value).flatMap(texts)
  return []
}

describe('rules of the web UI', () => {
  it('never promises a complete uninstall, and uses no em dash and no exclamation mark', () => {
    const all = texts(t)
    expect(all.length).toBeGreaterThan(200)
    for (const text of all) {
      expect(text, text).not.toMatch(/100\s?%|complete(ly)? (removed|uninstalled)|fully removed|\u2014|\u2013|!/)
    }
    // "Completed" is the name of one job outcome. No other text uses the word for an uninstall.
    expect(all.filter((text) => /\bcomplete\b/i.test(text))).toEqual([])
  })

  it('keeps every text of the interface in text.ts', () => {
    for (const file of sources.filter((f) => f.pathname.endsWith('.tsx'))) {
      const code = read(file)
      // A JSX text node with a word in it, or a quoted sentence in an attribute, would be text outside text.ts.
      expect(code.match(/>\s*[A-Z][a-z]+ [a-z][^<>{}]*</g) ?? [], file.pathname).toEqual([])
      expect(code.match(/(aria-label|title|placeholder|alt)="[^"]+"/g) ?? [], file.pathname).toEqual([])
    }
  })

  it('has no inline style: the content security policy blocks it', () => {
    for (const file of sources) expect(read(file), file.pathname).not.toMatch(/\bstyle=|\.style\.|dangerouslySetInnerHTML|innerHTML/)
  })

  it('names colours only in the two variable blocks of styles.css', () => {
    const css = read(new URL('styles.css', SRC)).replace(/\/\*[\s\S]*?\*\//g, '')
    const blocks = css.match(/:root(\[data-theme='dark'\])? \{[^}]*\}/g)!
    expect(blocks.length).toBeGreaterThanOrEqual(2)
    const rest = blocks.slice(0, 2).reduce((text, block) => text.replace(block, ''), css)
    expect(rest.match(/#[0-9a-fA-F]{3,8}\b|\b(rgb|hsl|oklch)a?\(/g) ?? []).toEqual([])
    // Light and dark define the same colours.
    const namesOf = (block: string) => [...block.matchAll(/(--[\w-]+):\s*#/g)].map((m) => m[1]).sort()
    expect(namesOf(blocks[1]!)).toEqual(namesOf(blocks[0]!))
    for (const file of sources.filter((f) => !f.pathname.endsWith('.css'))) {
      expect(read(file).match(/#[0-9a-fA-F]{6}\b/g) ?? [], file.pathname).toEqual([])
    }
  })

  it('keeps the lines of what an uninstaller printed, and wraps them inside the box', () => {
    // A failure message has up to 2000 characters and line ends (dpkg prints many lines). Without this rule the
    // lines run together. Measured in a browser by tests/window-measure.mjs (`?fails=`).
    const css = read(new URL('styles.css', SRC)).replace(/\/\*[\s\S]*?\*\//g, '')
    const rule = /\.said \.path \{([^}]*)\}/.exec(css)
    expect(rule).not.toBeNull()
    expect(rule![1]).toMatch(/white-space: pre-wrap;/)
    expect(rule![1]).toMatch(/overflow-wrap: anywhere;/)
    // Nothing shortens the text: no line clamp, no fixed height, no dots.
    for (const name of ['said', 'result']) {
      for (const [, body] of css.matchAll(new RegExp(`\\.${name}[^{,]*\\{([^}]*)\\}`, 'g'))) {
        expect(body, name).not.toMatch(/line-clamp|max-height|text-overflow|overflow: hidden/)
      }
    }
  })

  it('keeps the rules for a small window, which is also the page at 200 percent', () => {
    // What these rules do is measured in a browser by tests/window-measure.mjs. This test only holds them in
    // place: without them the lists shrink to one letter a line and the bar of buttons covers the rows.
    const css = read(new URL('styles.css', SRC)).replace(/\/\*[\s\S]*?\*\//g, '')
    const block = (query: string) => {
      const start = css.indexOf(`@media ${query} {`)
      expect(start, query).toBeGreaterThan(-1)
      const end = css.indexOf('\n}\n', start)
      return css.slice(start, end).replace(/\s+/g, ' ')
    }
    const small = block('(max-width: 719px)')
    expect(small).toContain('.split { grid-template-columns: minmax(0, 1fr); }')
    expect(small).toContain('.col-version, .col-source { display: none; }')
    expect(small).toContain('.table-wrap { overflow-x: auto; }')
    expect(small).toMatch(/\.table \{ min-width: \d+px; \}/)
    expect(small).toMatch(/\.table\.wide \{ min-width: \d+px; \}/)
    const low = block('(max-width: 719px), (max-height: 479px)')
    expect(low).toContain('.action-bar { position: static; }')
    const lowest = block('(max-height: 479px)')
    expect(lowest).toContain('.frame { overflow: auto; }')
    expect(lowest).toContain('.sidebar { overflow-y: auto; }')
    // A button grows with its letters, and the bar of buttons wraps before its text is squeezed.
    expect(css).toMatch(/\.button \{[^}]*min-height: 32px;/)
    expect(css).not.toMatch(/\.button \{[^}]*[^-]height: 32px;/)
    expect(css).toMatch(/\.action-bar \{[^}]*flex-wrap: wrap;/)
    // The two wide tables are marked, so only they may scroll sideways.
    for (const screen of ['Recovery', 'History']) {
      expect(read(new URL(`screens/${screen}.tsx`, SRC))).toContain('className="table wide"')
    }
    expect(read(new URL('screens/Applications.tsx', SRC))).toContain('className="table"')
  })

  it('keeps room for the name beside the size column, and the button of the details in sight', () => {
    // What these rules do was measured in a browser (tests/window-measure.mjs). Without them the name of an
    // application gets a few points beside the open detail and below 1120 points, and its row grows to many lines.
    const css = read(new URL('styles.css', SRC)).replace(/\/\*[\s\S]*?\*\//g, '')
    const block = (query: string) => {
      const start = css.indexOf(`@media ${query} {`)
      expect(start, query).toBeGreaterThan(-1)
      return css.slice(start, css.indexOf('\n}\n', start)).replace(/\s+/g, ' ')
    }
    expect(css).toMatch(/\.table \.col-size-app \{\s*width: 96px;\s*padding-inline-start: 4px;\s*\}/)
    expect(block('(max-width: 1215px)')).toContain('.has-panel .col-version { display: none; }')
    expect(block('(max-width: 1119px)')).toContain('.col-source { display: none; }')
    // Only below 560 points is the size left out of the list. From 560 to 719 it stays, as the plan says.
    expect(block('(max-width: 559px)')).toContain('.col-size-app { display: none; }')
    expect(block('(max-width: 719px)')).not.toContain('col-size')
    // "more than" is a small line of its own, so the row is as high as every other one.
    const screen = read(new URL('AppSize.tsx', SRC))
    expect(screen).toContain('<span className="cell-sub">{t.size.moreThanLead}</span>')
    // The dash of a size that is not known is drawn here, with a colour of the palette.
    expect(css).toMatch(/\.size-none::before \{\s*content: '\\2013';\s*color: var\(--text-secondary\);\s*\}/)
    // The button stays in sight above a long list of places, and stands still in a small window.
    expect(css).toMatch(/\.panel-actions\.stay \{[^}]*position: sticky;[^}]*bottom: 0;[^}]*background: linear-gradient\(to bottom, transparent, var\(--behind\) 12px\);/)
    // The space below the last line of a panel is content, so "the bottom" is the same place in every web view.
    expect(css).toMatch(/\.panel \{[^}]*padding: 16px 20px 0;/)
    expect(css).toMatch(/\.panel::after \{[^}]*height: 8px;/)
    expect(block('(max-width: 719px), (max-height: 479px)')).toContain('.panel-actions.stay { position: static; }')
    expect(read(new URL('screens/Applications.tsx', SRC))).toContain('className="panel-actions stay"')
  })

  it('talks to Rust only through ipc.ts, with no plugin package and no network call', () => {
    for (const file of sources) {
      const code = read(file)
      if (!file.pathname.endsWith('/src/ipc.ts')) expect(code, file.pathname).not.toMatch(/@tauri-apps/)
      expect(code, file.pathname).not.toMatch(/@tauri-apps\/plugin|\bfetch\(|XMLHttpRequest|WebSocket|https?:\/\//)
    }
    const pkg = JSON.parse(read(new URL('../package.json', import.meta.url))) as { dependencies: Record<string, string> }
    expect(Object.keys(pkg.dependencies).sort()).toEqual(['@tauri-apps/api', 'lucide-react', 'react', 'react-dom'])
  })

  it('loads the sample backend only where there is no Tauri, and never in a normal build', () => {
    const main = read(new URL('main.tsx', SRC))
    expect(main).toMatch(/!inApp && \(import\.meta\.env\.DEV \|\| import\.meta\.env\.MODE === 'mock'\)/)
    for (const file of sources.filter((f) => !f.pathname.includes('/mock/') && !f.pathname.endsWith('/main.tsx'))) {
      expect(read(file), file.pathname).not.toMatch(/from '\.\.?\/(mock|\.\.\/mock)/)
    }
  })
})

describe('rules of the Rust tests', () => {
  // Rust drops the fields of a value in the order they are written. On Windows a folder cannot be
  // removed while a handle into it is open, so a test's temp folder that goes first stays behind.
  it('drops the temp folder of a test after everything that holds a handle into it', () => {
    const roots = [new URL('../../crates/', import.meta.url), new URL('../src-tauri/src/', import.meta.url)]
    const rust = roots
      .flatMap(files)
      .filter((file) => file.pathname.endsWith('.rs') && !file.pathname.includes('/target/'))
      // Code that never runs on Windows.
      .filter((file) => !/\/(adapter-linux|adapter-macos)\/|\/fsops\/src\/unix\//.test(file.pathname))
    let seen = 0
    for (const file of rust) {
      for (const [, name, body] of read(file).matchAll(/struct (\w+) \{\n((?:[^}]*\n)*?)\s*\}/g)) {
        const fields = body!.split('\n').filter((line) => /^\s*(pub(\([a-z]+\))? )?\w+: /.test(line))
        if (!fields.some((line) => /\bTempDir,/.test(line))) continue
        seen += 1
        expect(fields.at(-1), `${file.pathname}: ${name}`).toMatch(/\bTempDir,/)
      }
    }
    expect(seen).toBeGreaterThanOrEqual(10)
  })
})
