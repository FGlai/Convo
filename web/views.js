const mark = html`<svg width="32" height="32" viewBox="350 330 1350 1350" aria-hidden="true"><defs>
<linearGradient id="mark-main" x1="470" y1="650" x2="1380" y2="1510" gradientUnits="userSpaceOnUse"><stop stopColor="#2697D7"/><stop offset="1" stopColor="#49A7DE"/></linearGradient>
<linearGradient id="mark-tail" x1="1220" y1="590" x2="1420" y2="1510" gradientUnits="userSpaceOnUse"><stop stopColor="#A9D4EC"/><stop offset="1" stopColor="#92CBE9"/></linearGradient>
</defs><path d="M1215 606C1010 468 735 535 585 758c-185 275-80 646 208 758 276 107 565-30 674-291" fill="none" stroke="url(#mark-main)" strokeWidth="255" strokeLinecap="round"/><path d="M1215 606c169 93 264 283 222 474" fill="none" stroke="url(#mark-tail)" strokeWidth="255" strokeLinecap="round"/><path d="M1467 1225c-113 251-398 393-674 291" fill="none" stroke="url(#mark-tail)" strokeWidth="255" strokeLinecap="round"/></svg>`
function Tip({label='?',description}){
  const [rect,set]=useState(null)
  const show=e=>set(e.currentTarget.getBoundingClientRect())
  return html`<span className="tip" tabIndex="0" onFocus=${show} onBlur=${()=>set(null)} onMouseEnter=${show} onMouseLeave=${()=>set(null)}>
    ${label}${rect&&createPortal(html`<span role="tooltip" className="bubble" style=${{left:Math.min(rect.left,innerWidth-304),top:Math.max(8,rect.top-54)}}>${description}</span>`,document.body)}</span>`
}
function Chart({n}){
  const p=n.props, d=p.data, bars=p.chartStyle==='bar', compare=d.every(a=>a.previous!=null)
  const all=d.flatMap(a=>compare?[a.value,a.previous]:[a.value])
  const lo=Math.min(...all,0), hi=Math.max(...all,0)||(lo===0?1:0)
  const x=i=>40+700*(bars||d.length===1?(i+.5)/d.length:i/(d.length-1))
  const y=v=>158-140*(v-lo)/(hi-lo)
  const path=k=>d.reduce((s,v,i)=>{
    const mid=(x(i-1)+x(i))/2
    return !i?'M'+x(i)+' '+y(v[k]):s+` C${mid} ${y(d[i-1][k])} ${mid} ${y(v[k])} ${x(i)} ${y(v[k])}`
  },'')
  const grad='a'+Math.abs(Array.from(n.id).reduce((a,c)=>((a*31+c.charCodeAt(0))|0),0))
  const width=Math.min(48,700/d.length*(compare ? .32 : .6))
  const bar=(v,i,other)=>{
    const value=other?v.previous:v.value
    const cx=x(i)+width*(compare?(other ? .55 : -.55):0)
    return html`<rect x=${cx-width/2} y=${Math.min(y(0),y(value))} width=${width} height=${Math.max(1,Math.abs(y(value)-y(0)))} fill=${other?'#a3b8d9':'#3864f6'}>
      <title>${v.label} · ${display(other?p.compare:p.legend)} ${value} ${display(p.unit)}</title></rect>`
  }
  return html`<div className="chart"><div className="horizontal muted"><span>单位 · ${display(p.unit)||'数值'}</span>
    <span className="grow"/><i/>${display(p.legend)||'本期'}${compare&&html`<span>◦ ${display(p.compare)||'同期'}</span>`}</div>
    <svg viewBox="0 0 778 192" role="img" aria-label=${bars?'柱状图':'趋势图'}><defs><linearGradient id=${grad} x1="0" y1="0" x2="0" y2="1">
    <stop offset="0%" stopColor="#3864f6" stopOpacity=".19"/><stop offset="100%" stopColor="#3864f6" stopOpacity="0"/></linearGradient></defs>
    ${[0,1,2,3,4].map(i=>{const tick=lo+(hi-lo)*i/4;return html`<g key=${i}><path stroke="#e5eaf2" d=${'M40 '+y(tick)+'H740'}/><text x="0" y=${y(tick)+4}>${+tick.toFixed(1)}</text></g>`})}
    ${bars?html`<path stroke="#c0cde0" d=${'M40 '+y(0)+'H740'}/>`:html`<g>
      ${d.length>1&&html`<path fill=${'url(#'+grad+')'} d=${path('value')+' L740 158H40Z'}/>`}
      ${compare&&html`<path d=${path('previous')} fill="none" stroke="#a3b8d9" strokeWidth="2"/>`}
      ${compare&&d.length===1&&html`<circle cx=${x(0)} cy=${y(d[0].previous)} r="3.3" fill="#a3b8d9"/>`}
      <path d=${path('value')} stroke="#3864f6" fill="none" strokeWidth="2.6"/></g>`}
    ${d.map((v,i)=>html`<g key=${i}>
      ${bars?bar(v,i,false):html`<circle cx=${x(i)} cy=${y(v.value)} r="3.3" fill="white" stroke="#3864f6" strokeWidth="2"><title>${v.label} · ${v.value}</title></circle>`}
      ${bars&&compare&&bar(v,i,true)}
      ${i%Math.ceil(d.length/10)===0&&html`<text textAnchor="middle" x=${x(i)} y="184">${v.label}</text>`}</g>`)}
    </svg></div>`
}
function Field({p,data}){
  const value=data.get(p.bind)??''
  const type=p.inputType==='datetime'?'datetime-local':['number','date'].includes(p.inputType)?p.inputType:'text'
  const change=e=>data.set(p.bind,type==='number'&&e.target.value!==''?Number(e.target.value):
    type==='datetime-local'?e.target.value.replace('T',' '):e.target.value)
  const ph=display(p.placeholder)
  const control=p.inputType==='select'?html`<select value=${value} onChange=${change}>
    ${!p.options.includes(String(value))&&html`<option value=${value}>${value===''?'未选择':'保留原值 · '+display(value)}</option>`}
    ${p.options.map((o,i)=>html`<option key=${i} value=${o}>${o}</option>`)}</select>`:
    p.inputType==='textarea'?html`<textarea rows="3" value=${value} placeholder=${ph} onChange=${change}/>`:
    html`<input type=${type} value=${type==='datetime-local'?display(value).replace(' ','T'):value} placeholder=${ph} onChange=${change}/>`
  return html`<label className="field"><span>${p.label}${p.tooltip&&html`<${Tip} description=${display(p.tooltip)}/>`}</span>${control}</label>`
}

function Action({n,e,title}){
  const mine=e.busy===n.id
  return html`<button className=${'action '+(n.props.variant==='secondary'?'secondary':'primary')} disabled=${!!e.busy} onClick=${()=>e.action(n)}>
    ${mine&&html`<span className="spinner"/>`}${mine?'处理中':display(title)||n.props.label}</button>`
}

function NodeView({node:n,engine:e}){
  const p=n.props, data=e.data
  const children=n.children.map(child=>html`<${NodeView} key=${child.id} node=${child} engine=${e}/>`)
  const tone=['up','down','success','error','danger','warn'].includes(p.tone)?p.tone:'info'
  const badge=(v,style=tone)=>html`<span className=${'badge '+style}>${display(v)}</span>`
  switch(n.type){
    case 'card':return html`<article className="card block">
      ${(p.title||p.subtitle)&&html`<div className="horizontal"><div className="grow"><h2>${p.title}</h2>${p.subtitle&&html`<small>${p.subtitle}</small>`}</div>${p.tag&&badge(p.tag,'quiet')}</div>`}
      ${children}</article>`
    case 'row':return html`<div className="grid" style=${{'--cols':p.cols||2}}>${children.length?children:html`<small>空栏 · 可按父节点添加组件</small>`}</div>`
    case 'field':return html`<${Field} p=${p} data=${data}/>`
    case 'chart':return html`<${Chart} n=${n}/>`
    case 'button':return html`<${Action} n=${n} e=${e}/>`
    case 'divider':return html`<div className="divider">${p.label}</div>`
    case 'toggle':return html`<label className="toggle"><input type="checkbox" role="switch" checked=${!!data.get(p.bind)} onChange=${ev=>data.set(p.bind,ev.target.checked)}/>${p.label}</label>`
    case 'text':
      if(p.variant==='h1')return html`<div className="horizontal"><div className="grow"><h1>${p.text}</h1><small>${display(p.subtitle)}</small></div>
      ${p.actionId==='sample'&&scenes[e.index].id==='monitor'&&html`<button className=${e.watching?'stop':''} disabled=${e.active&&!e.watching} onClick=${()=>e.watch()}>${e.watching?'停止采样':'持续采样'}</button>`}
      ${p.actionLabel&&html`<${Action} n=${n} e=${e} title=${p.actionLabel}/>`}</div>`
      return html`<div className=${p.variant==='agent'?'notice info':p.variant==='muted'?'muted':''}>${p.variant==='agent'?'✦　':''}${p.text}</div>`
    case 'metric':{
      const arr=p.spark||[], lo=Math.min(...arr),hi=Math.max(...arr)
      return html`<article className="metric block"><small>${p.label}</small><strong>${p.value}</strong>
        <div className="horizontal">${p.delta&&badge(p.delta)}<small>${display(p.hint)||'环比'}</small>
          <span className="grow"/>${arr.length>1&&html`<svg className="spark" viewBox="0 0 100 30">
          <polyline stroke=${tone==='down'?'#f36c86':tone==='info'?'#8661ec':'#3864f6'} fill="none" strokeWidth="2" strokeLinejoin="round" points=${arr.map((v,i)=>i*98/(arr.length-1)+','+(28-25*(v-lo)/Math.max(.01,hi-lo))).join(' ')}/></svg>`}
        </div></article>`}
    case 'progress':return html`<div className="progress"><div className="horizontal">${display(p.label)}<span className="grow"/><b>${p.value}%</b></div>
      <div className="bar"><span className=${tone} style=${{width:p.value+'%'}}/></div></div>`
    case 'list':{
      const items=p.bind?data.get(p.bind):p.items
      if(!Array.isArray(items))return html`<div className="notice error">列表绑定类型不一致</div>`
      return html`<div className="items">${items.map((item,i)=>html`<label key=${i} className=${item?.done?'done':''}>${p.bind?
        html`<input type="checkbox" checked=${!!item?.done} onChange=${ev=>data.set(p.bind,items.map((v,j)=>i===j?{...v,done:ev.target.checked}:v))}/>`:
        html`<i/>`}${typeof item==='string'?item:display(item?.text)}</label>`)}</div>`}
    case 'table':return html`<div className="table"><table><thead><tr>${p.columns.map((c,i)=>html`<th key=${i}>${c}</th>`)}</tr></thead>
       <tbody>${p.rows.map((r,i)=>html`<tr key=${i}>${r.map((c,j)=>html`<td key=${j}>${!j&&html`<i/>`}${display(c)}</td>`)}</tr>`)}</tbody></table></div>`
    case 'avatar':return html`<div className="horizontal"><div className="avatar">${Array.from(p.name)[0]}</div><div className="grow"><h2>${p.name}</h2><small>${display(p.subtitle)}</small></div>${p.badge&&badge(p.badge,'success')}</div>`
    case 'kv':return html`<div className="kv">${p.items.map(({k,v},i)=>html`<div key=${i} className="horizontal">${k}<span className="grow"/><b>${display(v)}</b></div>`)}</div>`
    case 'badge':return badge(p.text)
    case 'alert':case 'error':return html`<div className=${'notice '+(n.type==='error'?'error':tone)}>${p.message}</div>`
    case 'tooltip':return html`<${Tip} label=${display(p.label)||'查看说明'} description=${p.text}/>`
    case 'quote':return html`<blockquote>${p.text}<small>${display(p.author)}</small></blockquote>`
    case 'timeline':return html`<div className="timeline">${p.items.map((it,i)=>html`<div key=${i}><div className="horizontal"><i/><b>${it.title}</b><span className="grow"/><small>${it.time}</small></div><small>${it.desc}</small></div>`)}</div>`
    default:return html`<div className="notice error">未注册的组件</div>`
  }
}

function overlay(body,close){
  return createPortal(html`<div className="shade" onMouseDown=${ev=>{if(ev.currentTarget===ev.target)close()}}>
    <section className="modal" role="dialog" aria-modal="true" tabIndex="-1">${body}</section></div>`,document.body)
}
function Builder({e,close}){
  const [index,setIndex]=useState(0),[raw,setRaw]=useState({}),[parent,setParent]=useState(''),[err,setErr]=useState('')
  const spec=catalog[index]
  const choose=i=>{setIndex(i);setRaw({});setErr('')}
  const get=k=>raw[k]??(spec?display(spec.props[k]):'')
  const change=k=>ev=>setRaw({...raw,[k]:ev.target.value})
  const insert=()=>{
    let payload=get('ndjson')
    try{
      if(spec){
        const props=Object.fromEntries(Object.entries(spec.props).map(([k,v])=>[k,typeof v==='string'?get(k):JSON.parse(get(k))]))
        let uid=e.sequence+1
        while(e.nodes.has('custom-'+uid))uid++
        payload=JSON.stringify(validate({id:'custom-'+uid,parentId:parent||null,type:spec.type,props}))
      }
      if(!payload.trim()||bytes(payload)>1048576)throw new Error('请填写 1 MiB 以内的节点数据')
      const before=e.errors
      e.insert(payload+'\n');e.traceTab='模型输出';e.scroll=true
      close()
      e.notify(before===e.errors?'已添加到画布':'已导入，错误行显示为占位',before===e.errors)
    }catch(err){setErr(err.message)}
  }
  return overlay(html`<div className="builder">
    <header className="horizontal"><h2>添加组件</h2><small>${catalog.length} 个模板</small><div className="grow"/><button onClick=${close}>关闭</button></header>
    <div className="choose"><aside><button onClick=${()=>choose(-1)} className=${!spec?'on':''}>粘贴 NDJSON</button>
    ${catalog.map((t,i)=>html`<button key=${i} className=${i===index?'on':''} onClick=${()=>choose(i)}>${t.name}</button>`)}</aside>
    <div className="properties">
      <h2>${spec?spec.name:'批量添加或更新'}</h2>
      ${spec?html`<div className="properties-inner">
        <label className="field">添加到<select value=${parent} onChange=${ev=>setParent(ev.target.value)}><option value="">画布根节点</option>
          ${Array.from(e.nodes.values()).filter(n=>['card','row'].includes(n.type)).map(n=>html`<option key=${n.id} value=${n.id}>${n.props.title||n.id} · ${n.id}</option>`)}</select></label>
        ${Object.entries(spec.props).map(([k,v])=>html`<label className="field" key=${k}>${k}${typeof v==='object'?
          html`<textarea rows="4" value=${get(k)} onChange=${change(k)}/>`:html`<input value=${get(k)} onChange=${change(k)}/>`}</label>`)}</div>`:
        html`<label className="field">每行一个节点。重复 id 会更新对应组件。<textarea rows="12" value=${get('ndjson')} onChange=${change('ndjson')}/></label>`}
    </div></div>
    <footer className="horizontal"><span className="err">${err}</span><div className="grow"/><button onClick=${close}>取消</button><button className="primary" onClick=${insert}>添加到画布</button></footer></div>`,close)
}
function tokens(s){
  return s.split(/("(?:[^"\\]|\\.)*"?|-?\d+(?:\.\d+)?|true|false|null)/g).map((v,i,parts)=>{
    if(!(i%2))return v
    const key=parts[i+1]?.trimStart().startsWith(':')
    return html`<span key=${i} className=${key?'key':v.startsWith('"')?'str':'literal'}>${v}</span>`
  })
}
const Log=React.memo(({line,number,problem,live})=>html`<div className=${'line '+(problem?'bad':live?'live':'')} title=${problem}>
  <span>${String(number).padStart(2,'0')}</span><code>${tokens(line)}${live&&html`<em/>`}</code></div>`)
function Inspector({e}){
  const list=useRef(),follow=useRef(true)
  const raw=e.traceTab==='模型输出'
  const rows=raw?e.lines:JSON.stringify(e.traceTab==='数据'?e.data.snapshot():e.request,null,2).split('\n').map((line,i)=>({line,number:i+1}))
  useLayoutEffect(()=>{if(raw&&follow.current)list.current.scrollTop=list.current.scrollHeight},[e.characters,raw,e.serial])
  const copy=async()=>{
    try{await navigator.clipboard.writeText(rows.map(r=>r.line).join('\n')+(raw?'\n'+e.partial:''));e.notify('已复制到剪贴板')}
    catch{e.notify('浏览器未允许复制，请直接选中文字。',false)}
  }
  const last=Array.from(e.nodes.values()).reverse().find(n=>['text','alert','error'].includes(n.type))
  const partial=e.partial.match(/"(?:text|message|title|label)"\s*:\s*"([^"]*)/)?.[1]
  return html`<aside className="inspector">
    <header className="horizontal">${['模型输出','数据','动作'].map(tab=>html`<button key=${tab} className=${e.traceTab===tab?'on':''} onClick=${()=>{e.traceTab=tab;follow.current=true;e.redraw()}}>${tab}</button>`)}
      <div className="grow"/><button onClick=${copy}>复制</button></header>
    ${raw&&html`<div className="readout"><div className="horizontal"><i/>NDJSON<div className="grow"/>${e.sequence} 行</div>
      <div>${partial||last?.props.text||last?.props.message||'等待界面节点'}</div></div>`}
    <div ref=${list} className="trace" onScroll=${ev=>{let s=ev.currentTarget;follow.current=s.scrollHeight-s.scrollTop-s.clientHeight<48}}>
    ${rows.map(r=>html`<${Log} key=${r.number} line=${r.line} number=${r.number} problem=${r.problem}/>`)}
    ${raw&&e.active&&html`<${Log} number=${e.sequence+1} line=${e.partial} live=${true}/>`}</div>
    <footer className="horizontal"><select aria-label="速度" value=${e.rate} onChange=${ev=>{e.rate=+ev.target.value;e.redraw()}}>
      <option value="0.25">0.25×</option><option value="1">1×</option><option value="3">3×</option><option value="10000">即时</option></select>
      ${e.active&&html`<button onClick=${()=>{e.paused=!e.paused;e.redraw()}}>${e.paused?'继续':'暂停'}</button>`}
      <div className="grow"/><button onClick=${()=>{follow.current=true;list.current.scrollTop=list.current.scrollHeight}}>跟随</button>
      <button onClick=${()=>{e.insert('{"id":\n{"id":1,"type":"text","props":{}}\n{"id":"bad","type":"script","props":{}}\n{"id":"recover","type":"alert","props":{"tone":"success","message":"错误行已隔离，后续节点正常渲染。"}}\n');e.scroll=true;e.notify('已注入 3 条异常节点',false)}}>注入坏节点</button></footer>
  </aside>`
}

function About({close}){
  return overlay(html`<div className="about">
    <div className="horizontal">${mark}<h2>个人工作台（Convo）</h2><div className="grow"/><button onClick=${close} aria-label="关闭帮助">×</button></div>
    <div className="about-intro"><b>聊一次，反复用</b><div>Convo — Chat once. Reuse always</div></div>
    <p>把一次有用的对话整理成工具，留下提示词、步骤、模板和结论。下次打开同一页，填入新的内容，接着做。</p>
    <p><b>在这里试用</b>　切换示例，试填表单，点「文字流」查看界面如何生成。这里使用本地模拟数据，刷新网页后会重置。</p>
    <p><b>保存并复用</b>　解压 Windows 版，双击 Convo.exe。按 Ctrl + T 使用本机工具，或选择模型定制自己的页面。按 Ctrl + J 回到个人工作台。</p>
    <a className="manual-link" href="./使用手册.html" target="_blank" rel="noopener">打开随包手册与常见问题 ↗</a>
    <div className="about-terms">
      <small>Convo ${convoInfo.version} · Copyright © 2026 Convo contributors</small>
      <p>本程序按 GNU AGPL 第 3 版授权，允许依照协议修改和再分发，不提供担保。Windows 发行包中的 Convo-source.zip 提供项目源码，网页库保留各自许可。</p>
      <details><summary>查看完整协议 · ${convoInfo.license}</summary><pre tabIndex="0">${convoInfo.terms}</pre></details>
    </div>
  </div>`,close)
}

function App(){
  const [,redraw]=useReducer(v=>v+1,0)
  const [narrow,setNarrow]=useState(innerWidth<980)
  const [log,setLog]=useState(innerWidth>=980)
  const ref=useRef(null),stage=useRef(null)
  if(!ref.current)ref.current=new StreamEngine(()=>{})
  const e=ref.current
  e.redraw=redraw
  useEffect(()=>{
    const resize=()=>{const next=innerWidth<980;if(next!==narrow){setNarrow(next);setLog(!next)}}
    window.addEventListener('resize',resize)
    window.__toast=message=>e.notify(String(message))
    return ()=>{window.removeEventListener('resize',resize);delete window.__toast}
  },[narrow])
  const close=()=>{e.builder=false;e.modal=null;e.about=false;redraw()}
  const help=()=>{e.about=true;redraw()}
  const reset=i=>{e.reset(i);stage.current.scrollTop=0}
  useEffect(()=>e.data.subscribe(redraw),[])
  const blocked=!!(e.modal||e.builder||e.about)
  useLayoutEffect(()=>{
    if(!blocked)return
    const old=document.activeElement
    const main=document.getElementById('root')
    main.inert=true
    document.querySelector('[role="dialog"]')?.focus()
    return ()=>{main.inert=false;old?.focus?.({preventScroll:true})}
  },[blocked])
  useEffect(()=>{
    const key=ev=>{
      if(ev.key==='Escape'){if(e.modal||e.builder||e.about)close();else if(e.active){e.abort();redraw()}}
      else if(ev.key==='F1'&&!e.modal&&!e.builder){ev.preventDefault();help()}
      else if(ev.ctrlKey&&ev.key.toLowerCase()==='b'&&!e.modal&&!e.builder&&!e.about){ev.preventDefault();setLog(v=>!v)}
      else if(ev.key==='Enter'&&e.modal&&!ev.repeat&&!ev.isComposing){
        if(document.activeElement?.tagName==='BUTTON')return
        ev.preventDefault()
        e.submit(e.modal.req)
      }
    }
    window.addEventListener('keydown',key)
    return ()=>window.removeEventListener('keydown',key)
  },[])
  useLayoutEffect(()=>{if(e.scroll){stage.current.scrollTop=stage.current.scrollHeight;e.scroll=false}})
  const nodes=e.tree()
  const overlayMode=new URLSearchParams(location.search).get('overlay')==='1'
  return html`<div className=${'app'+(log?' show-log':'')+(overlayMode?' overlay':'')}>
    <header className="top"><button className="brand horizontal" onClick=${help} title="使用帮助与开源协议 · F1" aria-label="Convo 使用帮助与开源协议">${mark}Convo<span aria-hidden="true">?</span></button><span className="tag">离线预览</span>
      <span className="status"><i/>${e.paused?'已暂停':e.status}</span><small>${e.nodes.size} 节点</small><small>${e.characters} 字符</small>
      <div className="grow"/><small className="desktop">聊一次，反复用 · 在 Convo.exe 中保存和复用工具</small>
      ${e.active&&html`<button className="stop" onClick=${()=>{e.abort();redraw()}}>中断</button>`}
      <button onClick=${()=>reset(e.index)} title="重放">${narrow?'↻':'↻　重放'}</button>
      <button className="primary" title="添加组件" onClick=${()=>{e.builder=true;redraw();if(narrow)setLog(false)}}>${narrow?'＋':'＋ 添加组件'}</button>
      <button onClick=${()=>setLog(!log)} title="Ctrl + B">${log?narrow?'画布':'收起流':'文字流'}</button>
    </header>
    <main>
      <section className="canvas">
        <nav>${scenes.map((s,i)=>html`<button key=${s.id} className=${i===e.index?'tab on':'tab'} onClick=${()=>reset(i)}>${s.label}</button>`)}</nav>
        <div className="stage" ref=${stage}>
          ${nodes.map(n=>html`<${NodeView} key=${n.id} node=${n} engine=${e}/>`)}
          ${!nodes.length&&html`<button className="empty" onClick=${()=>{e.builder=true;redraw()}}>＋ 选择组件或粘贴 NDJSON</button>`}
        </div>
      </section>
      <${Inspector} e=${e} key=${e.index}/>
    </main>
    ${e.modal&&overlay(html`<div className="confirm"><h2>${e.modal.title}</h2><small>本次提交仅调用本地模拟接口。</small>
      <div className="payload">${Object.entries(e.modal.req.payload).map(([k,v])=>html`<div key=${k} className="horizontal">${k}<div className="grow"/><b>${display(v)||'未填写'}</b></div>`)}</div>
      <div className="horizontal"><div className="grow"/><button onClick=${close}>取消</button><button className="primary" onClick=${()=>e.submit(e.modal.req)}>确认提交</button></div></div>`,close)}
    ${e.builder&&html`<${Builder} e=${e} close=${close}/>`}
    ${e.about&&html`<${About} close=${close}/>`}
    ${e.notice&&createPortal(html`<div role="status" className=${'toast '+(e.notice.ok?'good':'failed')}>${e.notice.message}<button onClick=${()=>{e.notice=null;redraw()}}>×</button></div>`,document.body)}
  </div>`
}
ReactDOM.createRoot(document.getElementById('root')).render(html`<${App}/>`)
