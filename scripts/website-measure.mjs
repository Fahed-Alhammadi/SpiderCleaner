// Measures the website (Website/) at every width from a small phone to a wide screen.
//
// It is not part of `npm test`: it needs a Chromium browser and playwright-core, which the project installs
// neither of. It serves the folder as GitHub Pages does, below /SpiderCleaner/, and draws every page of it
// (each *.html file) in Chromium.
//
//   npm i --prefix /some/scratch/folder playwright-core
//   PLAYWRIGHT_CORE=/some/scratch/folder/ node scripts/website-measure.mjs Website /some/scratch/out
//
// It starts the browser that Playwright brings (as in the Playwright container image, which the
// workflow Website uses in its job `layout`). Set PLAYWRIGHT_CHANNEL to "chrome" for an installed Google Chrome.
//
// Widths: 320 to 1440 px in steps of 8, and both sides of every width the style sheet names in a media
// query. A page at 200 percent is a window with half as many points, so 640 px stands for 1280 px at 200.
//
// What is measured at every width:
// - the page never scrolls sideways, and nothing that is shown lies outside it;
// - the header is one row: the brand and the links do not overlap, none is squeezed, none breaks into two
//   lines, none leaves the row;
// - no text is cut by a box that hides what does not fit, and no text is wider than its own box;
// - a table is never wider than the page or than the box it stands in;
// - every picture and every other file of the page loads, and the page reports no error.
// Any finding ends the run with exit code 1. The out folder gets report.json and a picture of each page at
// the first width of each finding.
//
// What it does not show: Safari and Firefox, a phone's own browser, a screen reader, colours and contrast.
import { createRequire } from 'node:module'
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import http from 'node:http'
import { extname, join, normalize, sep } from 'node:path'
import { pathToFileURL } from 'node:url'

const [site, out] = process.argv.slice(2)
if (!site || !out || !process.env.PLAYWRIGHT_CORE || !existsSync(join(site, 'index.html'))) {
  console.error('usage: PLAYWRIGHT_CORE=<folder with playwright-core>/ node scripts/website-measure.mjs <Website folder> <out folder>')
  process.exit(2)
}
const { chromium } = createRequire(pathToFileURL(process.env.PLAYWRIGHT_CORE).href)('playwright-core')
mkdirSync(out, { recursive: true })

const MIN = 320
const MAX = 1440
const STEP = 8
const PREFIX = '/SpiderCleaner/'
const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css',
  '.png': 'image/png',
  '.webp': 'image/webp',
  '.svg': 'image/svg+xml',
  '.woff2': 'font/woff2',
  '.txt': 'text/plain; charset=utf-8',
}
const root = normalize(site + sep)
const server = http.createServer((request, response) => {
  const path = decodeURIComponent(new URL(request.url, 'http://x').pathname)
  if (!path.startsWith(PREFIX)) return void response.writeHead(404).end()
  const file = normalize(join(root, path.slice(PREFIX.length) || 'index.html'))
  if (!file.startsWith(root) || !existsSync(file) || statSync(file).isDirectory()) return void response.writeHead(404).end()
  response.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream' })
  response.end(readFileSync(file))
})
await new Promise((done) => server.listen(0, '127.0.0.1', done))
const origin = `http://127.0.0.1:${server.address().port}`
const pages = readdirSync(site).filter((name) => name.endsWith('.html')).sort()

/** The widths the style sheets name in a media query, in px (1rem is the browser's 16 px). */
const breakpoints = () => {
  const found = new Set()
  const walk = (rules) => {
    for (const rule of rules) {
      if (rule.media) for (const m of rule.media.mediaText.matchAll(/(?:min|max)-width:\s*([\d.]+)(rem|em|px)/g)) found.add(Math.round(Number(m[1]) * (m[2] === 'px' ? 1 : 16)))
      if (rule.cssRules) walk(rule.cssRules)
    }
  }
  for (const sheet of document.styleSheets) walk(sheet.cssRules)
  return [...found]
}

const inspect = () => {
  const out = []
  const vw = document.documentElement.clientWidth
  const d = (el) => {
    if (!el) return 'nothing'
    const cls = typeof el.className === 'string' && el.className ? '.' + el.className.trim().split(/\s+/).join('.') : ''
    const text = (el.getAttribute('aria-label') ?? el.textContent ?? '').trim().replace(/\s+/g, ' ').slice(0, 40)
    return `${el.tagName.toLowerCase()}${cls} "${text}"`
  }
  const shown = (el) => el.checkVisibility({ visibilityProperty: true, opacityProperty: false })
  // Hidden from the eye and kept for a screen reader: the header row of the table on a narrow screen.
  const hiddenOnPurpose = (el) => {
    for (let up = el; up; up = up.parentElement) {
      const cs = getComputedStyle(up)
      if (cs.clipPath !== 'none' && cs.position === 'absolute' && up.getBoundingClientRect().width <= 1) return true
    }
    return false
  }
  const ownText = (el) => [...el.childNodes].filter((n) => n.nodeType === 3 && n.textContent.trim())
  /** The number of lines the element's own letters take. */
  const lines = (el) => {
    const tops = []
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT)
    for (let node; (node = walker.nextNode()); ) {
      if (!node.textContent.trim()) continue
      const range = document.createRange()
      range.selectNodeContents(node)
      for (const r of range.getClientRects()) if (r.width > 0 && !tops.some((top) => Math.abs(top - r.top) < r.height / 2)) tops.push(r.top)
    }
    return tops.length
  }
  const clippedBy = (el) => {
    const r = el.getBoundingClientRect()
    for (let up = el.parentElement; up; up = up.parentElement) {
      const cs = getComputedStyle(up)
      const ur = up.getBoundingClientRect()
      if ((cs.overflowX === 'hidden' || cs.overflowX === 'clip') && (r.left < ur.left - 1 || r.right > ur.right + 1)) return d(up)
    }
    return null
  }

  const page = document.documentElement
  if (page.scrollWidth > vw + 1) out.push(`PAGE scrolls sideways: ${page.scrollWidth} > ${vw}`)

  // The header: one row, nothing on top of another thing.
  for (const row of document.querySelectorAll('.header-row')) {
    const items = [...row.querySelectorAll('.brand, nav a')].filter(shown)
    const rr = row.getBoundingClientRect()
    const pad = getComputedStyle(row)
    const left = rr.left + parseFloat(pad.paddingLeft)
    const right = rr.right - parseFloat(pad.paddingRight)
    for (const [i, el] of items.entries()) {
      const r = el.getBoundingClientRect()
      if (r.left < left - 1 || r.right > right + 1) out.push(`HEADER item leaves the row: ${d(el)} ${Math.round(r.left)}..${Math.round(r.right)} of ${Math.round(left)}..${Math.round(right)}`)
      if (el.scrollWidth > el.clientWidth + 1) out.push(`HEADER item squeezed: ${d(el)} needs ${el.scrollWidth}, has ${el.clientWidth}`)
      if (lines(el) > 1) out.push(`HEADER item on ${lines(el)} lines: ${d(el)}`)
      for (const other of items.slice(i + 1)) {
        const o = other.getBoundingClientRect()
        if (Math.min(r.right, o.right) - Math.max(r.left, o.left) > 1 && Math.min(r.bottom, o.bottom) - Math.max(r.top, o.top) > 1) out.push(`HEADER items overlap: ${d(el)} and ${d(other)}`)
      }
    }
    if (items.length < 2) out.push(`HEADER shows ${items.length} of its items`)
  }

  for (const el of document.querySelectorAll('body *')) {
    if (!shown(el) || hiddenOnPurpose(el)) continue
    const r = el.getBoundingClientRect()
    const cs = getComputedStyle(el)
    if (r.width > 0 && r.height > 0 && (r.left < -1 || r.right > vw + 1)) out.push(`OUTSIDE the page: ${d(el)} ${Math.round(r.left)}..${Math.round(r.right)} of ${vw}`)
    if (el.matches('img') && (!el.complete || el.naturalWidth === 0)) out.push(`PICTURE did not load: ${el.getAttribute('src')}`)
    if (el.matches('table')) {
      const box = el.parentElement
      const inner = box.clientWidth - parseFloat(getComputedStyle(box).paddingLeft) - parseFloat(getComputedStyle(box).paddingRight)
      if (r.width > vw + 1) out.push(`TABLE wider than the page: ${Math.round(r.width)} > ${vw}`)
      if (r.width > inner + 1 || box.scrollWidth > box.clientWidth + 1) out.push(`TABLE wider than its box: ${Math.round(r.width)} > ${Math.round(inner)}`)
      for (const cell of el.querySelectorAll('th, td')) {
        if (!shown(cell) || hiddenOnPurpose(cell)) continue
        const c = cell.getBoundingClientRect()
        if (c.right > r.right + 1 || c.left < r.left - 1) out.push(`TABLE cell outside the table: ${d(cell)}`)
      }
    }
    if (ownText(el).length === 0) continue
    if (cs.display !== 'inline' && el.scrollWidth > el.clientWidth + 1) {
      const how = cs.overflowX === 'visible' ? 'wider than its box' : cs.textOverflow === 'ellipsis' ? 'shortened with dots' : cs.overflowX === 'auto' || cs.overflowX === 'scroll' ? 'scrolls sideways' : 'cut'
      out.push(`TEXT ${how}: ${d(el)} needs ${el.scrollWidth}, has ${el.clientWidth}`)
    }
    if ((cs.overflowY === 'hidden' || cs.overflowY === 'clip') && el.scrollHeight > el.clientHeight + 1) out.push(`TEXT cut in height: ${d(el)}`)
    const clip = clippedBy(el)
    if (clip) out.push(`TEXT cut by ${clip}: ${d(el)}`)
  }
  return [...new Set(out)]
}

const report = {}
const browser = await chromium.launch(process.env.PLAYWRIGHT_CHANNEL ? { channel: process.env.PLAYWRIGHT_CHANNEL } : {})
let measured = 0
for (const name of pages) {
  const page = await browser.newPage({ viewport: { width: MAX, height: 900 }, colorScheme: 'light' })
  const loading = []
  page.on('pageerror', (error) => loading.push(`PAGE error: ${String(error).split('\n')[0]}`))
  page.on('console', (message) => message.type() === 'error' && loading.push(`PAGE error: ${message.text().split('\n')[0]}`))
  page.on('requestfailed', (request) => loading.push(`FILE did not load: ${request.url().replace(origin, '')}`))
  page.on('response', (response) => response.status() >= 400 && loading.push(`FILE did not load: ${response.status()} ${response.url().replace(origin, '')}`))
  page.on('request', (request) => !request.url().startsWith(origin) && !request.url().startsWith('data:') && loading.push(`FILE from another place: ${request.url()}`))
  await page.goto(`${origin}${PREFIX}${name === 'index.html' ? '' : name}`, { waitUntil: 'networkidle' })
  await page.evaluate(() => document.fonts.ready)
  const widths = new Set()
  for (let width = MIN; width <= MAX; width += STEP) widths.add(width)
  for (const edge of await page.evaluate(breakpoints)) for (const width of [edge - 1, edge, edge + 1]) if (width >= MIN && width <= MAX) widths.add(width)
  const seen = new Map()
  for (const width of [...widths].sort((a, b) => a - b)) {
    await page.setViewportSize({ width, height: 900 })
    // Two frames: the new width is laid out and drawn before it is measured.
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))))
    await page.evaluate(() => document.fonts.ready)
    const found = await page.evaluate(inspect)
    measured += 1
    for (const problem of found) {
      // The numbers change with every width: one finding is the sentence without them.
      const key = problem.replace(/-?\d+(\.\d+)?/g, 'N')
      if (!seen.has(key)) {
        seen.set(key, { first: problem, widths: [] })
        await page.screenshot({ path: join(out, `${name.replace(/\.html$/, '')}-${width}-${seen.size}.png`), fullPage: true })
      }
      seen.get(key).widths.push(width)
    }
  }
  for (const problem of new Set(loading)) seen.set(problem, { first: problem, widths: [] })
  report[name] = { widths: widths.size, findings: [...seen.values()] }
  await page.close()
}
await browser.close()
server.close()
writeFileSync(join(out, 'report.json'), JSON.stringify(report, null, 1))

/** 320, 328, 336, 600 becomes "320 to 336, 600". */
const ranges = (list) => {
  const parts = []
  for (let i = 0; i < list.length; ) {
    let j = i
    while (j + 1 < list.length && list[j + 1] - list[j] <= STEP) j += 1
    parts.push(i === j ? `${list[i]}` : `${list[i]} to ${list[j]}`)
    i = j + 1
  }
  return parts.join(', ')
}
let failed = 0
for (const [name, { widths, findings }] of Object.entries(report)) {
  failed += findings.length
  console.log(`\n=== ${name}: ${widths} widths, ${findings.length} findings`)
  for (const { first, widths: at } of findings) console.log(`- ${first}${at.length ? `  [at ${ranges(at)} px]` : ''}`)
}
console.log(failed === 0 ? `\nNothing found from ${MIN} to ${MAX} px (${pages.length} pages, ${measured} measurements).` : `\n${failed} findings between ${MIN} and ${MAX} px.`)
process.exit(failed === 0 ? 0 : 1)
