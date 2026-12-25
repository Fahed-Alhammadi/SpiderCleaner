// Makes the pictures of the README in docs/assets/: the header, which is a drawing, and the three feature
// pictures. The feature pictures do NOT come from the window screenshots in screenshots/desktop/: they are
// the app's own interface drawn by a browser at two pixels per point, with the sample backend in the place
// of the Rust side (scripts/mock-window.mjs says why and what differs from a window of the app).
// Needs a Chromium browser, playwright-core (the project installs neither) and a mock build of the interface:
//   npm i --prefix /some/scratch/folder playwright-core
//   (cd desktop && npm ci && npx vite build --mode mock --outDir /some/scratch/mock)
//   PLAYWRIGHT_CORE=/some/scratch/folder/ MOCK_DIST=/some/scratch/mock node scripts/readme-pictures.mjs
// It starts Google Chrome. Set PLAYWRIGHT_CHANNEL to another channel, or to "bundled" for the browser that
// Playwright brings itself (as in the Playwright container image).
// The fonts of the header are the website's own (Website/fonts/), so its letters are the same on every
// system. The feature pictures have the letters of the system that runs the browser.
import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { mockPictures } from './mock-window.mjs'

const from = process.env.PLAYWRIGHT_CORE ? pathToFileURL(process.env.PLAYWRIGHT_CORE.replace(/\/?$/, '/')).href : import.meta.url
const { chromium } = createRequire(from)('playwright-core')
const root = fileURLToPath(new URL('../', import.meta.url))
// docs/assets/icon.png is the project icon, scaled to 256 px. It is never redrawn or recoloured.
const font = (f) => 'data:font/woff2;base64,' + readFileSync(root + 'Website/fonts/' + f).toString('base64')
const icon = 'data:image/png;base64,' + readFileSync(root + 'docs/assets/icon.png').toString('base64')

const channel = process.env.PLAYWRIGHT_CHANNEL ?? 'chrome'
const browser = await chromium.launch(channel === 'bundled' ? {} : { channel })
let page = await browser.newPage({ viewport: { width: 1280, height: 560 }, deviceScaleFactor: 1.5 })

const draw = async (html, file) => {
  await page.setContent(`<style>*{box-sizing:border-box;margin:0}body{background:transparent}</style>${html}`, { waitUntil: 'load' })
  await page.evaluate(() => Promise.all([document.fonts.ready, ...[...document.images].map((i) => i.decode())]))
  await page.locator('#c').screenshot({ path: root + 'docs/assets/' + file, omitBackground: true })
}

// The header. One idea: an app goes out, what it left behind is reviewed, and the chosen leftovers
// move to a recovery folder. Three rows, one per step, on one thread (the web of the icon).
// It is a drawing, not a picture of the app. The names in it are made up.
// Colours: dark navy #111923 and #192433, blue #185AA6 and #75B5FF, gold #B98736 and #EBC27F.
const check = '<svg viewBox="0 0 16 16" fill="none" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 8.5l3 3 6-7"/></svg>'
const arrow = '<svg class="ar" viewBox="0 0 44 16" fill="none" stroke="#5b6f88" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 8h38M33 2l7 6-7 6"/></svg>'
await draw(`<style>
@font-face{font-family:Head;src:url(${font('bricolage-700.woff2')});font-weight:700}
@font-face{font-family:Body;src:url(${font('atkinson-next-400.woff2')});font-weight:400}
@font-face{font-family:Body;src:url(${font('atkinson-next-600.woff2')});font-weight:600 700}
#c{position:relative;width:1280px;height:560px;background:#111923;border-radius:22px;overflow:hidden;font-family:Body,system-ui,sans-serif;color:#eef4fc;-webkit-font-smoothing:antialiased}
.web{position:absolute;right:-40px;top:-40px;width:420px;height:420px;opacity:.07}
.b{position:absolute;left:64px;top:44px;display:flex;align-items:center;gap:14px;font-family:Head;font-weight:700;font-size:29px;letter-spacing:-.01em}
.b img{width:52px;height:52px}
.t{position:absolute;left:477px;top:196px;width:2px;height:252px;background:#39495c}
.row{position:absolute;left:64px;right:64px;height:112px;display:flex;align-items:center}
.w{width:380px;flex:none}
.w strong{display:block;font-family:Head;font-size:48px;line-height:50px;font-weight:700;letter-spacing:-.02em}
.w strong i{font-style:normal;color:#ebc27f}
.w p{font-size:16.5px;color:#acbbd0;margin-top:4px}
.n{width:66px;flex:none;display:flex;justify-content:center}
.n span{position:relative;width:30px;height:30px;border-radius:50%;background:#111923;border:2px solid #ebc27f;color:#ebc27f;font-size:14px;font-weight:700;display:flex;align-items:center;justify-content:center}
.d{flex:1;height:112px;background:#192433;border:1px solid #2b394a;border-radius:16px;display:flex;align-items:center;padding:0 22px;gap:14px}
.ar{width:44px;height:16px;flex:none}
.app{display:flex;align-items:center;gap:12px;flex:none}
.g{width:50px;height:50px;border-radius:12px;background:#2867af;display:flex;align-items:center;justify-content:center;font-weight:700;font-size:22px}
.app b{display:block;font-size:15.5px;font-weight:600}
.m{font-family:ui-monospace,"SF Mono",Menlo,Consolas,monospace;font-size:12.5px;color:#acbbd0}
.pill{flex:none;border:1px solid #39495c;border-radius:999px;padding:8px 14px;font-size:13.5px;font-weight:600;color:#75b5ff;background:#15202d}
.gone .g{background:none;border:2px dashed #39495c;color:#39495c}
.gone b{color:#acbbd0}
.ok{display:flex;align-items:center;gap:5px;font-size:12.5px;font-weight:600;color:#80d9aa}
.ok svg{width:13px;height:13px;stroke:#80d9aa}
.list{flex:1;display:grid;gap:7px}
.li{display:flex;align-items:center;gap:10px;font-size:13.5px}
.bx{width:17px;height:17px;border-radius:5px;border:1.5px solid #5b6f88;flex:none;display:flex;align-items:center;justify-content:center}
.bx.on{background:#ebc27f;border-color:#ebc27f}.bx.on svg{width:12px;height:12px;stroke:#111923}
.bx.no{border-style:dashed;border-color:#39495c}
.li .m{flex:1;color:#eef4fc}.li.off .m{color:#7d8ea5}
.tag{font-size:12px;font-weight:600;border-radius:6px;padding:2px 8px;flex:none}
.tag.a{color:#ebc27f;background:#ebc27f1f}.tag.c{color:#acbbd0;background:#ffffff12}.tag.p{color:#7d8ea5;background:#ffffff0a}
.box{flex:none;width:286px;height:76px;border-radius:12px;border:1.5px solid #b98736;background:#b987361a;padding:11px 14px;display:flex;flex-direction:column;justify-content:space-between}
.box small{font-size:12.5px;font-weight:700;color:#ebc27f;letter-spacing:.01em}
.back{flex:1;display:grid;gap:6px;justify-items:start}
.back b{font-size:15px;font-weight:600}
.back span{font-size:13px;color:#acbbd0}
.back svg{width:92px;height:18px}
</style>
<div id="c">
<svg class="web" viewBox="0 0 420 420" fill="none" stroke="#fff" stroke-width="2.5" stroke-linecap="round"><path d="M420 0L0 150M420 0L90 330M420 0L250 420M420 0L380 420M420 0L60 20"/><path d="M290 8Q300 40 296 46Q300 70 318 100Q330 110 352 122Q372 124 408 124"/><path d="M176 4Q196 70 186 84Q200 140 236 180Q262 200 304 222Q346 228 398 232"/><path d="M70 12Q100 100 84 120Q110 210 160 256Q200 290 262 318Q320 332 388 336"/></svg>
<div class="b"><img src="${icon}" alt="">SpiderCleaner</div>
<div class="t"></div>
<div class="row" style="top:140px">
  <div class="w"><strong>Uninstall<i>.</i></strong><p>With the system's own uninstaller</p></div>
  <div class="n"><span>1</span></div>
  <div class="d">
    <div class="app"><div class="g">N</div><div><b>Example Notes</b><span class="m">com.example.notes</span></div></div>
    ${arrow}<div class="pill">System uninstaller</div>${arrow}
    <div class="app gone"><div class="g">N</div><div><b>Gone</b><span class="ok">${check}checked again</span></div></div>
  </div>
</div>
<div class="row" style="top:266px">
  <div class="w"><strong>Review<i>.</i></strong><p>See what it left behind, and why</p></div>
  <div class="n"><span>2</span></div>
  <div class="d">
    <div class="list">
      <div class="li"><div class="bx on">${check}</div><span class="m">Caches/com.example.notes</span><span class="tag a">cache, verified</span></div>
      <div class="li"><div class="bx"></div><span class="m">Preferences/com.example.notes.plist</span><span class="tag c">settings, you decide</span></div>
      <div class="li off"><div class="bx no"></div><span class="m">Application Support/Example Shared</span><span class="tag p">shared, left alone</span></div>
    </div>
  </div>
</div>
<div class="row" style="top:392px">
  <div class="w"><strong>Recover<i>.</i></strong><p>Leftovers are moved, not deleted</p></div>
  <div class="n"><span>3</span></div>
  <div class="d">
    <div class="box"><small>Recovery folder</small><span class="m" style="color:#eef4fc">Caches/com.example.notes</span></div>
    <div class="back"><svg viewBox="0 0 92 18" fill="none" stroke="#ebc27f" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 9h86M81 3l7 6-7 6"/></svg><b>Restore when you want</b><span>Gone only when you choose "Delete for good"</span></div>
  </div>
</div>
</div>`, 'header.png')

// The feature pictures: a part of the interface, cut to what it shows, with rounded corners. The page is
// 1120 x 760 points, like the window, drawn at two pixels per point: a picture is 1800 pixels wide.
// Nothing is drawn over or recoloured.
if (!process.env.MOCK_DIST) throw new Error('MOCK_DIST is not set: the folder of "vite build --mode mock"')
const shots = await mockPictures(browser, process.env.MOCK_DIST, 'light', 2)
const cut = (png, x, y, w, h, out) =>
  draw(
    `<style>#c{width:${w}px;height:${h}px;border-radius:14px;overflow:hidden;position:relative;border:1px solid #c9d3e0}
#c img{position:absolute;left:${-x}px;top:${-y}px;width:1120px;height:760px}</style><div id="c"><img src="data:image/png;base64,${png.toString('base64')}" alt=""></div>`,
    out,
  )
await page.close()
page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2 })
// Left of 220 is the sidebar, above 40 the bar that says "Sample data".
await cut(shots.removed, 220, 40, 900, 400, 'feature-uninstall.png')
await cut(shots.leftovers, 220, 40, 900, 606, 'feature-leftovers.png')
// Two rows (the two caches of the sample application) and the bar with the buttons below them.
await cut(shots.recovery, 220, 40, 900, 320, 'feature-recovery.png')

await browser.close()
