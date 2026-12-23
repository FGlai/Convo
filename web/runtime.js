const {scenes, catalog, convoInfo} = JSON.parse(document.getElementById('convo-assets').textContent)
const {useEffect, useState, useRef, useReducer, useLayoutEffect} = React
const {createPortal} = ReactDOM
const html = htm.bind(React.createElement)
const {z} = Zod

const bytes = text=>new TextEncoder().encode(text).length
function keyPath(raw){
  const s=String(raw??'').trim(),key=s.replace(/^@(path|command):/,'').trim()
  return s.startsWith('@command:') && !key.startsWith('/') ? '/'+key : key
}
const clean=s=>!/[\u0000-\u001f\u007f-\u009f]/u.test(s)
const isPath = s => bytes(keyPath(s))<=256 && clean(keyPath(s)) && /^\/[^/]+(\/[^/]+)*$/u.test(keyPath(s)) &&
  !keyPath(s).split('/').some(k => ['.', '..', '__proto__', 'constructor', 'prototype'].includes(k))
const nodeId = z.string().min(1).refine(s => bytes(s)<=128 && clean(s) && !s.startsWith('~') && !!s.trim())
const wire = z.object({
  id: nodeId, parentId: nodeId.nullish(), type: z.enum([...new Set(catalog.map(t => t.type)), 'input']),
  props: z.record(z.unknown())
})
const string = z.string()
const required = string.refine(v=>!!v.trim())
const scalar = z.union([string,z.number().finite(),z.boolean(),z.null()])
const chartNumber=z.number().min(-1e12).max(1e12)
const label = z.object({label: required})
const message = z.object({message: required})
const content = z.object({text: required})
const bind = string.refine(isPath)
const schemas = {
  card: z.object({title:string.optional(),subtitle:string.optional()}),
  row: z.object({cols:z.number().int().min(1).max(4).optional()}),
  divider: z.object({label:string.optional()}),
  field: label.extend({bind,value:scalar.optional(),inputType:z.enum(['input','text','number','select','textarea','date','datetime']).optional(),
    options:z.array(string).min(1).max(80).optional()}).refine(p=>p.inputType!=='select'||!!p.options),
  button: label.extend({actionId:required,context:z.record(z.unknown()).optional()}),
  toggle: label.extend({bind,value:z.boolean().optional()}), tooltip: content, text: content.extend({actionLabel:string.optional()}), quote: content, badge: content,
  error: message, alert: message,
  metric: label.extend({value:z.union([string,z.number().finite()]),spark:z.array(chartNumber).max(120).optional()}),
  progress: z.object({value:z.number().min(0).max(100)}),
  avatar: z.object({name:required}),
  chart: z.object({chartStyle:z.enum(['bar','line']).optional(),data:z.array(z.object({label:string,value:chartNumber,previous:chartNumber.nullish()})).min(1).max(120)}),
  table: z.object({columns:z.array(string).min(1).max(100),rows:z.array(z.array(scalar)).max(200)})
    .refine(p=>p.rows.every(r=>r.length===p.columns.length)),
  kv: z.object({items:z.array(z.object({k:string,v:scalar})).max(100)}),
  timeline: z.object({items:z.array(z.object({title:string,time:string.optional(),desc:string.optional()})).max(100)}),
  list: z.object({items:z.array(z.union([string,z.object({text:string,done:z.boolean().optional()})])).max(200),bind:bind.optional()})
}
const display = v => v == null ? '' : typeof v==='object' ? JSON.stringify(v) : String(v)
function validate(raw) {
  const result=wire.safeParse(raw)
  if(!result.success) throw new Error(result.error.issues[0].path.includes('type')?'未注册的组件类型':'节点结构无效')
  const node=result.data
  if(node.type==='input')node.type='field'
  if(!schemas[node.type].safeParse(node.props).success)throw new Error('属性无效 · '+node.type)
  const p=node.props
  if(node.type!=='chart'&&p.chartStyle!==undefined)throw new Error('只有图表可以指定 chartStyle')
  for(const key of ['title','subtitle','text','label','message','actionLabel','actionId',
      'placeholder','variant','tone','author','tag','unit','compare','legend','tooltip']){
    if(p[key]!==undefined&&typeof p[key]!=='string')throw new Error(key+' 必须是文本')
  }
  if(p.actionLabel&&!required.safeParse(p.actionId).success)throw new Error('操作需要 actionId')
  if(p.confirm!==undefined&&!['string','boolean'].includes(typeof p.confirm))throw new Error('确认信息必须是文本或布尔值')
  if(p.context!==undefined&&(!z.record(z.unknown()).safeParse(p.context).success||Object.keys(p.context).length>100||
     Object.values(p.context).some(v=>typeof v==='string'&&v.startsWith('@path:')&&!isPath(v))))throw new Error('动作参数无效')
  if(node.type==='field'&&p.inputType==='select'&&p.value!==undefined&&!p.options.includes(p.value))throw new Error('默认值不在下拉选项中')
  return node
}

function bindingKind({type,props:p}){
  if(!p.bind||!['field','list','toggle'].includes(type))return
  if(type!=='field')return type
  return ['number','date','datetime'].includes(p.inputType)?p.inputType:'text'
}

function fitsEditor(kind,value){
  if(value==null||value==='')return true
  if(kind==='text')return typeof value!=='object'
  if(kind==='number')return /^(?:[+-]?(?:\d+\.?\d*|\.\d+)(?:[Ee][+-]?\d+)?)$/.test(value)&&Number.isFinite(Number(value))
  const input=document.createElement('input')
  input.type=kind==='datetime'?'datetime-local':'date'
  input.value=String(value)
  return input.value!==''&&input.value.replace('T',' ')===value
}

function createModel() {
  const subscribers=new Set()
  const values=new Map()
  const publish=()=>subscribers.forEach(f=>f())
  return {
    reset(seed){values.clear();Object.entries(seed).forEach(([k,v])=>values.set(k,v))},
    get(path){return values.get(keyPath(path))},
    set(path,value){if(isPath(path)){values.set(keyPath(path),value);publish()}},
    initialize({type,props:p}){
      if(!['field','toggle','list'].includes(type)||!p.bind)return
      const key=keyPath(p.bind),current=values.get(key)
      if(values.has(key)){
        if(p.inputType!=='select'||(current!=null&&current!==''))return
      }else if(values.size>=1024)throw new Error('本地字段已达上限')
      const value=type==='list'?p.items.map(i=>typeof i==='string'?{text:i,done:false}:i):
        (p.value??(type==='toggle'?false:p.options?.[0]??''))
      values.set(key,value)
    },
    subscribe(f){subscribers.add(f);return()=>subscribers.delete(f)},
    snapshot(){return Object.fromEntries(values)}
  }
}

class StreamEngine {
  constructor(redraw){
    this.redraw=redraw
    this.data=createModel()
    this.rate=1
    this.serial=0
    this.noticeId=0
    this.builder=false
    this.traceTab='模型输出'
    this.reset(0)
  }
  reset(i){
    this.abort()
    this.index=i
    this.sample=0
    this.nodes=new Map()
    this.lines=[]
    this.traceBytes=0
    this.characters=0
    this.sequence=0
    this.errors=0
    this.request=null
    this.modal=null
    this.notice=null
    this.data.reset(scenes[i].initial)
    this.play(scenes[i].raw)
  }
  notify(message,ok=true){
    const id=++this.noticeId
    this.notice={message,ok}
    this.redraw()
    clearTimeout(this.noticeTimer)
    this.noticeTimer=setTimeout(()=>{if(this.noticeId===id){this.notice=null;this.redraw()}},3300)
  }
  abort(){
    this.serial++
    clearTimeout(this.watchTimer)
    this.watching=false
    cancelAnimationFrame(this.raf)
    this.busy=null
    this.active=false
    this.paused=false
    this.partial=''
    this.status='已中断'
  }
  watch(){
    if(this.watching){this.abort();this.redraw();return}
    if(this.active||this.busy||scenes[this.index].id!=='monitor'||!this.nodes.has('samples'))return
    const token=++this.serial
    this.watching=true
    this.active=true
    this.status='生成中'
    this.traceTab='模型输出'
    let pending=[]
    const tick=()=>{
      if(this.serial!==token)return
      if(!this.paused){
        if(!pending.length)pending=Array.from(mock({actionId:'sample'},this).nodes.map(n=>JSON.stringify(n)+'\n').join(''))
        this.push(pending.splice(0,76).join(''))
        this.redraw()
      }
      this.watchTimer=setTimeout(tick,this.paused?75:pending.length?28:580)
    }
    tick()
  }
  emit(line){
    if(!line.trim())return
    this.sequence++
    let node,problem
    try{
      if(bytes(line)>65536)throw new Error('单行超过 64 KiB')
      node=validate(JSON.parse(line.replace(/^\uFEFF/,'')))
      if(!this.nodes.has(node.id)&&this.nodes.size>=1024)throw new Error('画布达到 1024 个节点上限')
      const children=new Map(),kind=bindingKind(node),key=keyPath(node.props.bind)
      for(const n of this.nodes.values()){
        if(kind&&bindingKind(n)&&keyPath(n.props.bind)===key&&bindingKind(n)!==kind){
          if(n.id!==node.id||node.type!=='field'||n.type!=='field')throw new Error('绑定的数据类型不兼容')
          if(!fitsEditor(kind,this.data.get(key)))throw new Error('当前值不符合新格式，已保留原控件和草稿')
        }
        if(!n.parentId)continue
        if(!children.has(n.parentId))children.set(n.parentId,[])
        children.get(n.parentId).push(n.id)
      }
      const height=id=>1+Math.max(0,...(children.get(id)??[]).map(height))
      let id=node.parentId,depth=height(node.id)
      while(id){
        if(id===node.id||++depth>16)throw new Error('循环引用或嵌套过深')
        const parent=this.nodes.get(id)
        if(parent&&!['row','card'].includes(parent.type))throw new Error('父节点不是容器')
        id=parent?.parentId
      }
      if(!['row','card'].includes(node.type)&&children.has(node.id)){
        throw new Error('已有子节点，请使用容器')
      }
      this.data.initialize(node)
    }catch(e){
      problem=e instanceof SyntaxError?'JSON 解析失败':e.message
      this.errors++
      node={id:this.nodes.size>=1024?'~limit':'~error-'+this.errors,type:'error',props:{message:problem}}
    }
    this.nodes.set(node.id,node)
    line=line.slice(0,65536)
    this.lines.push({line,number:this.sequence,problem,size:bytes(line)})
    this.traceBytes+=this.lines.at(-1).size
    while(this.traceBytes>2*1024*1024||this.lines.length>600)this.traceBytes-=this.lines.shift().size
  }
  resolveOrphans(){
    for(const n of this.nodes.values()){
      if(!n.parentId||this.nodes.has(n.parentId))continue
      const message='找不到父节点 '+n.parentId+'，已将 '+n.id+' 移至画布'
      n.parentId=null
      this.errors++
      const id=this.nodes.size>=1024?'~limit':'~error-'+this.errors
      this.nodes.set(id,{id,type:'error',props:{message}})
    }
  }
  push(fragment,final=false){
    this.characters+=Array.from(fragment).length
    const lines=(this.partial+fragment).split('\n')
    this.partial=lines.pop()
    lines.forEach(l=>this.emit(l.replace(/\r$/,'')))
    if(final){if(this.partial)this.emit(this.partial);this.partial=''}
  }
  insert(raw){
    const saved=this.partial
    this.partial=''
    this.push(raw,true)
    this.partial=saved
    if(!this.active)this.resolveOrphans()
    this.redraw()
  }
  play(raw,reply=null){
    const token=++this.serial
    const content=Array.from(raw)
    this.partial=''
    this.paused=false
    this.active=!!raw
    this.status=reply?'等待响应':raw?'生成中':'就绪'
    this.traceTab='模型输出'
    let i=reply?0:Math.min(content.length,Math.max(0,content.indexOf('\n')+1)+16)
    this.push(content.slice(0,i).join(''))
    let last=performance.now(),hold=reply?380:0,credit=0
    const tick=now=>{
      if(token!==this.serial)return
      // The first RAF timestamp can predate the click that started this
      // stream. Never move the cursor backwards and replay a partial prefix.
      const ms=Math.max(0,now-last);last=Math.max(last,now)
      if(!this.paused){
        if(hold>0)hold-=ms
        else {
          this.status='生成中'
          credit+=ms*Math.max(.6,content.length/(reply?460:1050))*this.rate
          const amount=Math.max(0,Math.floor(credit));credit-=amount
          const end=Math.min(content.length,i+amount)
          this.push(content.slice(i,end).join(''),end===content.length)
          i=end
          if(i===content.length){
            this.resolveOrphans()
            this.active=false
            this.status=reply&&!reply.ok?'操作失败':'已完成'
            if(reply){
              this.busy=null
              if(reply.commit&&reply.ok)reply.commit()
              this.notify(reply.message,reply.ok)
              this.scroll=true
            }
          }
        }
        this.redraw()
      }
      if(this.active)this.raf=requestAnimationFrame(tick)
    }
    if(this.active)this.raf=requestAnimationFrame(tick)
    this.redraw()
  }
  action(node){
    if(this.busy||this.modal)return
    if(this.active)this.abort()
    const p=node.props
    const payload=Object.fromEntries(Object.entries(p.context??{}).map(([k,v])=>[k,typeof v==='string'&&v.startsWith('@path:')?this.data.get(v)??null:v]))
    const req={actionId:p.actionId,nodeId:node.id,payload}
    if(p.confirm){this.modal={title:p.confirm===true?'确认执行此操作？':display(p.confirm),req};this.redraw()}
    else this.submit(req)
  }
  submit(req){
    if(this.busy)return
    this.modal=null
    this.busy=req.nodeId
    this.request=req
    let result
    try{result=mock(req,this)}
    catch{result={ok:false,message:'请核对动作参数',nodes:[{id:'result',type:'alert',props:{tone:'danger',message:'请核对动作参数'}}]}}
    this.play(result.nodes.map(n=>JSON.stringify(n)+'\n').join(''),result)
  }
  tree(){
    const nodes=new Map(Array.from(this.nodes,([key,n])=>[key,{...n,children:[]}]))
    const roots=[]
    for(const n of nodes.values()){
      const p=nodes.get(n.parentId)
      if(p)p.children.push(n)
      else if(!n.parentId||!this.active)roots.push(n)
    }
    return roots
  }
}

function mock({actionId:id,payload:p},engine) {
  const node=(key,type,props,parentId=null)=>({id:key,parentId,type,props})
  const result=(message,ok=true,extra=[])=>({message,ok,nodes:[node('result','alert',{message,tone:ok?'success':'danger'}),...extra]})
  const data=engine.data
  const seq=engine.serial
  switch(id){
    case 'createSubscription': {
      if(!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(p.email??''))return result('邮箱格式有误，请填写有效的账单邮箱。',false)
      if(!Number.isInteger(+p.seats)||+p.seats<1||+p.seats>500)return result('席位数量需要是 1 至 500 的整数。',false)
      return result(`已为 ${p.email} 创建 ${p.plan} 订阅，共 ${p.seats} 个席位。`,true,[
        node('invoice','field',{label:'发票抬头',bind:'/invoice',placeholder:'单位名称'}),
        node('billing','button',{label:'保存开票信息',actionId:'invoice',context:{title:'@path:/invoice'}})])
    }
    case 'invoice':return p.title?.trim()?result('已保存开票信息 · '+p.title):result('请填写发票抬头。',false)
    case 'summary':return result('简报已生成 · '+p.region,true,[
      node('report','text',{text:'12 月营收达到 28.2 万元，比 11 月增长 25.9%。建议优先跟踪企业客户的年末回款。'+(p.memo?' 关注事项：'+p.memo:'')})])
    case 'addTask':case 'saveTasks':{
      const items=[...(p.tasks||[])]
      if(id==='addTask'){
        if(!p.text?.trim())return result('请填写新任务。',false)
        if(items.length>=100)return result('最多 100 项任务。',false)
        items.push({text:p.text.trim(),done:false})
      }
      const done=items.filter(i=>i.done).length
      const reply=result(`已同步 ${done} / ${items.length} 项进度`,true,[
        node('progress','progress',{label:'当前进度',value:Math.round(done*100/Math.max(items.length,1))},'tasks'),
        node('list','list',{bind:'/tasks',items},'tasks')])
      reply.commit=()=>{
        if(data.get('/tasks')===p.tasks)data.set('/tasks',items)
        if(id==='addTask'&&data.get('/newTask')===p.text)data.set('/newTask','')
      }
      return reply
    }
    case 'followUp':return result(`已为${p.name}安排${p.method} · ${p.priority}优先级`,true,[
      node('reminder','field',{label:'提醒时间',bind:'/when',inputType:'select',options:['明天上午','明天下午','下周一']}),
      node('remind','button',{label:'设置提醒',actionId:'remind',context:{when:'@path:/when'}})])
    case 'remind':return result('提醒时间 · '+p.when)
    case 'sample':{
      const t=++engine.sample,value=140+(t*37)%104
      const points=(engine.nodes.get('samples')?.props.data??[]).slice(-6)
      const minutes=(630+t*5)%1440
      points.push({label:[Math.floor(minutes/60),minutes%60].map(n=>String(n).padStart(2,'0')).join(':'),value})
      return {ok:true,message:'已接收一组新采样',nodes:[
        node('p95','metric',{label:'P95 延迟',value:value+' ms',delta:value>200?'偏高':'正常',tone:value>200?'warn':'up',spark:points.map(pt=>pt.value)},'metrics'),
        node('rps','metric',{label:'每秒请求',value:2150+(t*113)%500,delta:'实时',tone:'info',spark:[10,14,11,18,13,21,19,17+t%10]},'metrics'),
        node('samples','chart',{unit:'ms',legend:'P95',data:points},'latency')]}
    }
    case 'threshold':{
      if(!(p.limit>0))return result('上限需要大于 0。',false)
      const v=({'商品检索':91,'支付网关':216})[p.service]??engine.nodes.get('samples')?.props.data.at(-1)?.value??182
      return result(`${p.service} · 当前 ${v} ms，${v>p.limit?'超出':'低于或等于'}阈值 ${p.limit} ms。`,v<=p.limit)
    }
    case 'estimate':{
      if(![p.days,p.people].every(n=>Number.isInteger(+n)&&n>0&&n<=100)||p.rail===''||!(p.rail>=0))return result('请核对行程人数、天数及交通费。',false)
      const sum=+p.rail+p.days*p.people*({'上海':650,'深圳':600,'杭州':530,'成都':450}[p.city]??450)
      return result(`${p.city}行程预计花费 ¥${sum.toFixed(2)}`,true,[
        node('approver','field',{label:'审批人',bind:'/approver',inputType:'select',options:['部门负责人','财务负责人']}),
        node('send','button',{label:'提交审批',actionId:'submitTrip',confirm:'确认提交审批？',context:{city:p.city,total:sum,approver:'@path:/approver'}})])
    }
    case 'submitTrip':return result(`已向${p.approver}提交${p.city}出差审批，预算 ¥${p.total}。`)
    case 'assign':return p.brief?.trim()?result('行动项已创建',true,[node('item-'+seq,'quote',{text:p.brief,author:p.owner+(p.urgent?' · 紧急':'')})]):result('请先填写工作内容。',false)
    case 'echo':return result('已收到提交数据',true,[node('values','kv',{items:Object.entries(p).map(([k,v])=>({k,v:display(v)}))})])
    default:return result('本地模拟未注册此动作。自定义按钮可使用 echo。',false)
  }
}
