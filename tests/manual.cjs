// Exercise the packaged manual as an offline reader, including narrow screens.
const assert = require('node:assert/strict')
const {existsSync, mkdirSync} = require('node:fs')
const {resolve} = require('node:path')
const {pathToFileURL, fileURLToPath} = require('node:url')
const {chromium} = require('playwright-core')
const file = resolve(process.argv[2] || resolve(__dirname, '../使用手册.html'))
const out = resolve(__dirname, '../target/screens')

async function main() {
  mkdirSync(out, {recursive:true})
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage({offline:true, viewport:{width:1366,height:860}})
    const errors = []
    page.setDefaultTimeout(4000)
    page.on('pageerror', e => errors.push(e.message))
    page.on('console', line => { if (line.type()==='error') errors.push(line.text()) })
    page.on('request', r => { if (!r.url().startsWith('file:')) errors.push(r.url()) })
    await page.goto(pathToFileURL(file).href)
    assert.ok((await page.title()).includes('Convo'))
    const count = await page.locator('main section').count()
    assert.ok(count >= 20)
    assert.equal(await page.locator('#toc a').count(),count)
    const links = await page.locator('a').evaluateAll(items=>items.map(a=>a.href))
    for (const link of links) {
      const url = new URL(link)
      if (url.protocol === 'https:') continue
      assert.equal(url.protocol,'file:')
      assert.ok(existsSync(fileURLToPath(url)),link)
      if (url.hash) assert.equal(await page.locator(url.hash).count(),1)
    }
    assert.ok(await page.evaluate(()=>{
      const pictures = [...document.images]
      return pictures.length >= 6 && pictures.every(i=>i.naturalWidth && i.alt && i.src.startsWith('data:image/png;'))
    }))
    await page.screenshot({path:resolve(out,'manual-desktop.png')})
    await page.keyboard.press('Control+k')
    const search = page.locator('#query')
    assert.ok(await search.evaluate(e=>document.activeElement === e))
    await search.fill('复盘 记录')
    const found = await page.locator('section:visible').count()
    assert.ok(found > 0 && found < count)
    assert.equal(await page.locator('#toc a:visible').count(),found)
    await search.fill('AGPL-3.0-only')
    assert.ok(await page.locator('#guide-2').isHidden())
    await page.locator('.jump a[href="#guide-2"]').click()
    assert.equal(await search.inputValue(),'')
    assert.ok(await page.locator('#guide-2').isVisible())
    await search.fill('zzzzzz-no-chapter')
    assert.equal(await page.locator('section:visible').count(),0)
    assert.match(await page.locator('#result').innerText(),/没有找到/)
    await page.keyboard.press('Escape')
    assert.equal(await page.locator('section:visible').count(),count)
    for (const width of [1024, 768, 390, 320]) {
      await page.setViewportSize({width,height:844})
      assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth <= innerWidth),width+'px')
      if (width===390) await page.screenshot({path:resolve(out,'manual-mobile.png')})
    }
    await page.locator('#menu').click()
    assert.equal(await page.locator('#menu').getAttribute('aria-expanded'),'true')
    await page.locator('#toc a[href="#privacy-4"]').click()
    assert.equal(await page.locator('#menu').getAttribute('aria-expanded'),'false')
    assert.ok(page.url().endsWith('#privacy-4'))
    const position = await page.locator('#privacy-4').boundingBox()
    assert.ok(position.y >= 64 && position.y < 180)
    await page.emulateMedia({media:'print'})
    assert.equal(await page.locator('section:visible').count(),count)
    assert.deepEqual(errors,[])
    console.log('PASS Convo manual',count,'sections,',links.length,'links, offline search, print and mobile navigation')
  } finally {
    await browser.close()
  }
}
main().catch(e=>{ console.error(e); process.exitCode=1 })
