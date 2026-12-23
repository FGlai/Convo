// Print the reviewed HTML offline. No paths from the build machine should enter the PDF.
const {chromium} = require('playwright-core')
const {resolve, dirname} = require('node:path')
const {pathToFileURL} = require('node:url')
const {readFileSync, mkdirSync, writeFileSync} = require('node:fs')
const {execFileSync} = require('node:child_process')
const assert = require('node:assert/strict')

const root = resolve(__dirname, '..')
const output = resolve(root, 'output/pdf/Convo-使用手册.pdf')
const uri = pathToFileURL(resolve(root, '使用手册.html')).href

function paginate() {
  const logo = document.querySelector('.logo').outerHTML
  const version = document.querySelector('.cover small').textContent.split(/\s+/).pop()
  const labels = Object.fromEntries([...document.querySelectorAll('#toc strong')].map(el=>[el.dataset.group,el.textContent]))
  const sections = new Map([...document.querySelectorAll('main section')].map(el=>[el.id,el]))
  const ids = [...sections.keys()]
  const fullText = [...sections.values()].flatMap(section=>[...section.children].map(e=>e.textContent.trim()))
  // Detach local Markdown links, preserving their titles. Section references
  // remain clickable within the document, and HTTPS citations stay intact.
  for (const link of document.querySelectorAll('main section a')) {
    const ref = link.getAttribute('href')
    if (!ref.startsWith('#') && !ref.startsWith('https://')) {
      const replacement = document.createElement('span')
      replacement.className = 'local'
      replacement.textContent = link.textContent
      link.replaceWith(replacement)
    }
  }
  const toc = [...sections].map(([id,section])=>({id, title:section.firstElementChild.textContent}))
  document.body.replaceChildren()
  const pages = []
  function sheet(label) {
    const el = document.createElement('article')
    el.className = 'sheet'
    el.innerHTML = `<div class="line-top">${logo}<b>Convo</b><span>个人工作台使用手册</span>
      <div class="category">${label}</div></div><div class="paper-body"></div>
      <div class="line-bottom"><span>Convo ${version}　 /　 AGPL-3.0-only</span><b></b></div>`
    document.body.append(el)
    pages.push(el)
    return el.querySelector('.paper-body')
  }
  const cover = sheet('Windows x64')
  const locations = {}
  function page(parts) {
    const group = parts[0].split('-')[0]
    const content = sheet(labels[group])
    for (const id of parts) {
      const section = sections.get(id)
      if (!section) throw new Error('Missing manual chapter '+id)
      locations[id] = pages.length
      section.firstElementChild.id = id
      content.append(...section.children)
    }
    return content
  }
  // Maintain deliberate breaks between walkthroughs, questions and reference
  // material. Check the list and page heights every time the guide changes.
  page(['guide-1']).classList.add('entry-page')
  page(['guide-2'])
  const setup = page(['guide-3'])
  const edit = sheet(labels.guide)
  const start = [...setup.children].findIndex(e=>e.textContent==='在原页连续修改')
  if (start<1) throw new Error('Review the page break in the walkthrough')
  const rest = [...setup.children].slice(start)
  edit.append(...rest)
  const share = page(['guide-4'])
  const choice = [...edit.children].findIndex(e=>e.textContent==='决定保留哪些内容')
  if (choice<1) throw new Error('Review the page break before saving a template')
  share.prepend(...[...edit.children].slice(choice))
  page(['guide-5'])
  page(['guide-6'])
  page(['guide-7'])
  page(['help-1'])
  page(['help-2'])
  page(['help-3'])
  page(['help-4'])
  page(['privacy-1', 'privacy-2'])
  page(['privacy-3'])
  page(['privacy-4','privacy-5'])
  page(['privacy-6'])
  page(['license-1'])
  page(['license-2','license-3','license-4'])
  if (ids.join(',') !== Object.keys(locations).join(',')) throw new Error('Review PDF section list')
  const printedText = [...document.querySelectorAll('.paper-body')].flatMap(e=>[...e.children].map(b=>b.textContent.trim()))
  if (fullText.join('')!==printedText.join('')) throw new Error('PDF layout lost or duplicated chapter text')
  const two = n=>String(n).padStart(2,'0')
  const index = group=>{
    const entries=toc.filter(t=>t.id.startsWith(group+'-')).map(({id,title})=>
      `<a href="#${id}">${title}<span>${two(locations[id])}</span></a>`)
    return `<div class="index-group"><h3>${labels[group]}</h3>${entries.join("")}</div>`
  }
  cover.innerHTML = `<div class="print-hero"><div class="emblem"></div><div class="eyebrow">CONVO　 /　 WINDOWS　 ${version}</div>
    <h1>个人工作台使用手册</h1><div class="slogan">聊一次，反复用</div>
    <div class="slogan-en">Convo — Chat once. Reuse always</div></div>
    <p class="intro">把一次有价值的对话变成下次能直接打开的工具。将有效的提示词、步骤、模板和结论留在同一页，每次只填有变化的内容。</p>
    <div class="index-cols"><div>${index("guide")}${index("help")}</div><div>${index("privacy")}${index("license")}</div></div>
    <div class="index-help"><b>第一次使用</b>　解压 Windows 版，双击 examples\\review\\start.cmd 试写一条每周复盘。无需模型账号。点上方目录可跳转到对应章节。</div>`
  cover.querySelector('.emblem').append(document.querySelector('.logo svg').cloneNode(true))
  const metrics = []
  for (const [i, item] of pages.entries()) {
    item.querySelector('.line-bottom b').textContent = two(i+1)+'   /   '+two(pages.length)
    const body = item.querySelector('.paper-body')
    const scale = (size, image, compact=false)=>{
      body.style.fontSize = size+'px'
      body.style.setProperty('--figure', image+'mm')
      body.classList.toggle('compact',compact)
      return body.scrollHeight <= body.clientHeight
    }
    const options=[[16,111],[15.5,101],[15,97],[15,89,true],[14.5,84,true],[14,75,true]]
    const chosen=options.find(v=>scale(...v))
    const bottom = body.lastElementChild.getBoundingClientRect().bottom - body.getBoundingClientRect().top
    metrics.push([i+1,chosen?.[0],Math.round(bottom),body.clientHeight])
    if (!chosen || body.scrollWidth>body.clientWidth || bottom>body.clientHeight) {
      throw new Error('Review PDF page '+(i+1)+' for overflow: '+JSON.stringify(metrics))
    }
  }
  return metrics
}

async function main() {
  execFileSync('python', [resolve(__dirname,'pack_manual.py'),'--check'],{stdio:'inherit'})
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage({offline:true,viewport:{width:1120,height:1300}})
    const errors = []
    page.on('request',r=>{if(r.url()!==uri)errors.push(r.url())})
    page.on('pageerror',e=>errors.push(e.message))
    await page.goto(uri)
    await page.emulateMedia({media:'print'})
    await page.addStyleTag({content:readFileSync(resolve(root,'web/print.css'),'utf8')})
    await page.evaluate(async()=>{
      await Promise.all([...document.images].map(i=>i.decode()))
      await document.fonts.ready
    })
    const metrics = await page.evaluate(paginate)
    assert.deepEqual(errors,[])
    console.log('Page, type size, used and available height:', JSON.stringify(metrics))
    const bytes = await page.pdf({preferCSSPageSize:true,printBackground:true,tagged:true,outline:true})
    for (const marker of ['file://',root,root.replaceAll('\\','/'),process.env.USERPROFILE]) {
      if (marker && bytes.includes(marker)) throw new Error('Local paths must not appear in the manual')
    }
    mkdirSync(dirname(output),{recursive:true})
    writeFileSync(output,bytes)
    console.log('Convo manual PDF',metrics.length,'pages',bytes.length,'bytes')
  } finally {
    await browser.close()
  }
}
main().catch(e=>{console.error(e); process.exitCode=1})
