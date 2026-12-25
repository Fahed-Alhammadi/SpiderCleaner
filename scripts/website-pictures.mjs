// Makes the pictures of the website in Website/images/:
//   icon-512.webp     the approved icon, edge to edge (assets/brand/proposed/full-1024.png), scaled to 512 px
//   og-image.png      the link preview, 1200 x 630, drawn with the website's own styles and fonts
//                     (the same card once more at 1280 x 640 as assets/brand/social-preview-1280x640.png,
//                     the size GitHub asks for under Settings, Social preview: the owner uploads it there)
//   screen-*.webp     the app's interface drawn by a browser at two pixels per point, light and dark, with
//                     the sample backend (scripts/mock-window.mjs says why, and what differs from a window)
// The icon is only scaled. It is never redrawn or recoloured.
// Needs a Chromium browser and playwright-core, like scripts/readme-pictures.mjs:
//   PLAYWRIGHT_CORE=/some/scratch/folder/ MOCK_DIST=/some/scratch/mock [PLAYWRIGHT_CHANNEL=bundled] node scripts/website-pictures.mjs
import { readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { mockPictures, WINDOW } from './mock-window.mjs'

const from = process.env.PLAYWRIGHT_CORE ? pathToFileURL(process.env.PLAYWRIGHT_CORE.replace(/\/?$/, '/')).href : import.meta.url
const { chromium } = createRequire(from)('playwright-core')
const root = fileURLToPath(new URL('../', import.meta.url))
const data = (file, type) => `data:${type};base64,` + readFileSync(root + file).toString('base64')

const channel = process.env.PLAYWRIGHT_CHANNEL ?? 'chrome'
const browser = await chromium.launch(channel === 'bundled' ? {} : { channel })
const page = await browser.newPage({ viewport: { width: 1200, height: 630 }, deviceScaleFactor: 1 })

// Draws an image on a canvas of the given size and returns it as WebP.
const webp = async (source, width, height, quality) => {
  await page.setContent('<canvas></canvas>')
  const url = await page.evaluate(
    async ({ src, width, height, quality }) => {
      const image = new Image()
      image.src = src
      await image.decode()
      const canvas = document.querySelector('canvas')
      canvas.width = width
      canvas.height = height
      const context = canvas.getContext('2d')
      context.imageSmoothingQuality = 'high'
      context.drawImage(image, 0, 0, width, height)
      return canvas.toDataURL('image/webp', quality)
    },
    { src: Buffer.isBuffer(source) ? 'data:image/png;base64,' + source.toString('base64') : data(source, 'image/png'), width, height, quality },
  )
  return Buffer.from(url.split(',')[1], 'base64')
}

writeFileSync(root + 'Website/images/icon-512.webp', await webp('assets/brand/proposed/full-1024.png', 512, 512, 0.92))

if (!process.env.MOCK_DIST) throw new Error('MOCK_DIST is not set: the folder of "vite build --mode mock"')
for (const [appearance, suffix] of [
  ['light', ''],
  ['dark', '-dark'],
]) {
  const shots = await mockPictures(browser, process.env.MOCK_DIST, appearance, 2)
  for (const name of ['applications', 'leftovers', 'recovery'])
    writeFileSync(root + `Website/images/screen-${name}${suffix}.webp`, await webp(shots[name], WINDOW.width * 2, WINDOW.height * 2, 0.9))
}

// The link preview. The styles are the website's, with the fonts and the icon put in as data.
const css = readFileSync(root + 'Website/style.css', 'utf8').replace(
  /url\("fonts\/([^"]+)"\)/g,
  (_, font) => `url("${data('Website/fonts/' + font, 'font/woff2')}")`,
)
const web = readFileSync(root + 'Website/index.html', 'utf8').match(/<svg class="web"[^>]*>(.*?)<\/svg>/s)[1]
// The same card in two sizes. Nothing is scaled: the card is laid out again on a canvas of each size.
const card = (width, height) =>
  `<!doctype html><html lang="en"><head><meta charset="utf-8"><style>${css}</style><style>
html,body{width:${width}px;height:${height}px;overflow:hidden}
.og{position:relative;width:${width}px;height:${height}px;display:flex;align-items:center;gap:56px;padding:0 84px}
.og img{width:330px;height:330px;margin-left:-28px;filter:drop-shadow(0 24px 30px rgb(0 0 0 / .35))}
.og .name{font:700 92px/1 var(--display);letter-spacing:-0.02em}
.og .line{margin-top:26px;font:400 38px/1.25 var(--sans);color:var(--on-band-2);max-width:14em}
.og .state{margin-top:30px;font:600 26px/1 var(--sans);color:var(--gold-light)}
.og .web{width:600px;opacity:.2}
</style></head><body><div class="band og"><svg class="web" viewBox="0 0 520 520">${web}</svg>
<img src="${data('assets/brand/proposed/full-1024.png', 'image/png')}" alt=""><div><div class="name">SpiderCleaner</div><div class="line">Uninstall an app. Then see what it left behind.</div><div class="state">Free and open source. macOS, Linux, Windows.</div></div>
</div></body></html>`
for (const [width, height, file] of [
  [1200, 630, 'Website/images/og-image.png'],
  [1280, 640, 'assets/brand/social-preview-1280x640.png'],
]) {
  await page.setViewportSize({ width, height })
  await page.setContent(card(width, height), { waitUntil: 'load' })
  await page.evaluate(() => Promise.all([document.fonts.ready, ...[...document.images].map((image) => image.decode())]))
  await page.screenshot({ path: root + file })
}

await browser.close()
