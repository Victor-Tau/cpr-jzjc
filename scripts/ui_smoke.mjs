// Run after installing Playwright in .cache/browser and generating .cache/ui-fixture.json.
import { chromium } from '../.cache/browser/node_modules/playwright/index.mjs'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { resolve, extname } from 'node:path'
import { createTheme, createThemeVars } from '../frontend/node_modules/@codex-proxy/ui/dist/theme/index.js'
const root=resolve(import.meta.dirname,'..')
// UI_DIST / UI_SHOTS let parallel builds run side by side without sharing frontend/dist.
const dist=resolve(root,process.env.UI_DIST||'frontend/dist'),shots=resolve(root,process.env.UI_SHOTS||'.cache')
const fixture=JSON.parse(await readFile(resolve(root,process.env.UI_FIXTURE||'.cache/ui-fixture.json'),'utf8'))
// Expected top candidate comes from the fixture: it is whatever lm-detector scored for the mock reply.
const topScore=fixture.report.rounds[0].score,topModel=topScore.prediction.replace(/[.]/g,'\\.'),topPercent=`${(topScore.probability*100).toFixed(1)}%`.replace('.','\\.')
fixture.bootstrap.groups.push({id:'group-normal',name:'正常组'})
fixture.themes=Object.fromEntries(['light','dark'].map(name=>[name,createThemeVars(createTheme({scheme:name}).tokens)]))
const browser=await chromium.launch({headless:true,args:['--no-sandbox']})
try {
  const page=await browser.newPage({viewport:{width:1440,height:1050}})
  const errors=[];page.on('pageerror',e=>errors.push(e.message))
  await page.addInitScript(f=>{
    f.revision=1
    if(location.search==='?migration')Object.assign(f.bootstrap.config,{reviewScheduleActions:true,autoMoveGroup:false})
    if(location.search==='?original') {
      for(const i of [0,2,3]) {
        f.accounts[i].groups=[f.bootstrap.groups.find(g=>g.id==='group-degraded')]
        f.accounts[i].originalGroupIds=i===2?[]:['group-test','group-normal']
      }
      f.bootstrap.config.manualRestoreOriginal=true
    }
    if(location.search==='?batch')f.bootstrap.config.targetGroupId='group-degraded'
    if(location.search==='?group-badges') {
      f.bootstrap.config.targetGroupId='group-degraded'
      f.bootstrap.config.pendingGroupId='group-test'
      f.accounts[0].groups=f.bootstrap.groups.slice(0,2)
    }
    window.__calls=[];window.__fixture=f
    if(location.search==='?account-race')window.holdNext='api/accounts'
    if(location.search==='?responsive'){
      f.bootstrap.config.triggerPlans=['team']
      window.pendingProgress=[]
    }
    // RS plugin pages may run outside a secure context where randomUUID is absent.
    try { Object.defineProperty(globalThis.crypto, 'randomUUID', { configurable:true, value:undefined }) } catch {}
    window.__randomUuidFallback = typeof globalThis.crypto?.randomUUID !== 'function'
    document.addEventListener('DOMContentLoaded',()=>{for(const [k,v] of Object.entries(f.themes.light))document.documentElement.style.setProperty(k,v)})
    window.codexProxyPlugin={version:2,theme:'light',async request(input){
      window.__calls.push(input)
      const b=f.bootstrap;let result={ok:true}
      if(location.search==='?account-race' && input.path==='api/progress' && !f.disabled) {
        f.disabled=true
        f.accounts[1].enabled=false
        b.jobs[0].disableState=f.report.disableState='disabled'
      }
      if(location.search==='?retry-config' && input.path==='api/bootstrap' && !f.failedConfig){
        f.failedConfig=true
        throw new Error('模拟配置读取失败')
      }
      if(location.search==='?responsive' && input.path==='api/accounts' && !window.failAccounts){
        await new Promise(resolve=>{window.failAccounts=resolve})
        throw new Error('模拟账户读取失败')
      }
      if(input.path==='api/bootstrap')result=b
      else if(location.search==='?account-race' && input.path==='api/accounts')result={accounts:f.accounts,nextOffset:null}
      else if(input.path==='api/accounts'){
        const offset=Number(new URLSearchParams(input.query).get('pageOffset')||0),end=Math.min(offset+13,f.accounts.length)
        result={accounts:f.accounts.slice(offset,end),nextOffset:null,pagination:{field:'accounts',snapshot:'ui-accounts',nextOffset:end<f.accounts.length?end:null}}
      }
      else if(input.path==='api/progress'){const revision='ui:'+f.revision,changed=new URLSearchParams(input.query).get('since')!==revision;result={revision,changed,dispatchReady:f.dispatchReady,jobs:changed?b.jobs:null,nextDue:b.nextDue,scheduleError:null,errorTrigger:b.errorTrigger}}
      else if(input.path==='api/jobs')result={jobs:b.jobs,banks:b.banks,nextDue:b.nextDue,scheduleError:null,errorTrigger:b.errorTrigger}
      else if(input.path==='api/passive')result={accounts:Array.from({length:65},(_,i)=>({accountId:i?'sample-'+i:'acct-test',requestId:i?'request-'+i:'request-passive',model:'gpt-6.3-astra',at:Date.now()-i*1000,reason:i===1?'Safety 已开启':'top_p 命中',normalCount:i===2?0:i===4?123456:120-i,abnormalCount:i===2||i===1?0:3+i,matched:i===2?null:i!==1,inScope:i!==3,signals:{websocket:i!==1,topP:0.98,explicit:i===1,safety:i===1?true:null}})),dropped:0}
      else if(input.path==='api/passive/reset')result={ok:true}
      else if(input.path==='api/report')result=f.report
      else if(input.path==='api/models')result={models:['gpt-6.1-sol','gpt-5.6-luna']}
      else if(input.path==='api/schedules/run'){result={matched:1,submitted:1,busy:0,overlap:0}}
      else if(input.path==='api/config'){const data=JSON.parse(input.body);b.config=data.config;b.configRevision++;result={config:data.config,revision:b.configRevision}}
      else if(input.path==='api/config/preview')result={config:JSON.parse(input.body).config}
      else if(input.path==='api/delete'){const data=JSON.parse(input.body),ids=data.ids||[data.id];let skipped=0;b.jobs=b.jobs.filter(j=>{if(!ids.includes(j.id))return true;if(['queued','running'].includes(j.status)){skipped++;return true}return false});result={deleted:ids.length-skipped,skipped}}
      else if(input.path==='api/retry-group'){f.report.groupState=b.jobs[0].groupState='moved';f.report.groupError=null;f.report.message=b.jobs[0].message='已确认降智；已关闭账户调度；已移入指定分组';f.revision++}
      else if(input.path==='api/dispatch' && f.dispatchReady)await new Promise(resolve=>{window.finishDispatch=resolve})
      else if(input.path==='api/move-normal' && JSON.parse(input.body).accountId){
        f.accounts.find(a=>a.id===JSON.parse(input.body).accountId).groups=[b.groups.find(g=>g.id==='group-test')]
        result={moved:true}
      }
      else if(['api/move-normal','api/move-degraded','api/move-original'].includes(input.path)){
        const {accountIds,targetGroupIds}=JSON.parse(input.body)
        if(f.failMove) return {status:400,contentType:'application/json',body:new TextEncoder().encode(JSON.stringify({error:{message:'模拟移组失败'}})).buffer}
        for(const a of f.accounts)if(accountIds.includes(a.id)){
          a.groups=targetGroupIds.map(id=>b.groups.find(g=>g.id===id))
          delete a.originalGroupIds
        }
        result={movedIds:accountIds}
      }
      else if(input.path==='api/submit')result={submitted:['ui-test']}
      else if(input.path==='api/banks/check'){b.banks.update.available={...b.banks.active,commit:'b'.repeat(40),hash:'c'.repeat(64)};b.banks.update.added=['new-model'];b.banks.update.checkedAt=Date.now();result=b.banks}
      else if(input.path==='api/banks/apply'){b.banks.previous=b.banks.active;b.banks.active=b.banks.update.available;b.banks.update.available=null;result=b.banks}
      else if(input.path==='api/banks/rollback'){[b.banks.active,b.banks.previous]=[b.banks.previous,b.banks.active];result=b.banks}
      if(location.search==='?responsive' && input.path==='api/progress') {
        if(!window.pendingProgress.length)result.jobs=[]
        const outcome=await new Promise(resolve=>window.pendingProgress.push(resolve))
        if(outcome==='fail')throw new Error('模拟进度刷新失败')
      }
      const body=new TextEncoder().encode(JSON.stringify(result)).buffer
      if(window.holdNext===input.path){
        window.holdNext=null
        await new Promise(resolve=>{window.releaseSnapshot=resolve})
      }
      return {status:200,contentType:'application/json',body}
    }}
  },fixture)
  await page.route('http://plugin.test/**',async route=>{
    if(new URL(route.request().url()).pathname==='/host.html') {
      await route.fulfill({contentType:'text/html',body:'<iframe src="/" sandbox="allow-scripts" style="width:100%;height:100vh;border:0"></iframe>'});return
    }
    if(new URL(route.request().url()).pathname==='/tall-host.html') {
      await route.fulfill({contentType:'text/html',body:'<body style="margin:0"><header style="height:80px"></header><main style="height:calc(100vh - 80px);overflow:auto"><iframe src="/?batch" sandbox="allow-scripts" style="display:block;width:100%;height:6000px;border:0"></iframe></main>'});return
    }
    try {const url=new URL(route.request().url()); const file=resolve(dist,url.pathname==='/'?'index.html':'.'+url.pathname);assert(file.startsWith(dist+'/'));const body=await readFile(file);await route.fulfill({body,contentType:({'.html':'text/html','.js':'text/javascript','.css':'text/css'})[extname(file)] || 'application/octet-stream'})}catch{await route.fulfill({status:404,body:''})}
  })
  // A delayed account list must not block editing, saving or retrying the directory.
  await page.goto('http://plugin.test/?responsive')
  await page.waitForFunction(()=>window.failAccounts && window.pendingProgress.length===1)
  await page.getByRole('button',{name:'参数配置',exact:true}).click()
  const editCooldown=page.getByRole('spinbutton',{name:'检测冷却时间（分钟）',exact:true})
  await editCooldown.fill('17')
  await page.getByRole('button',{name:'日志触发',exact:true}).click()
  assert.ok(await page.getByLabel('日志触发订阅筛选',{exact:true}).isDisabled())
  await page.getByRole('button',{name:'检测请求',exact:true}).click()
  await page.evaluate(()=>window.failAccounts())
  await page.getByText(/模拟账户读取失败/).waitFor()
  assert.equal(await editCooldown.inputValue(),'17')
  const saveSettings=page.getByRole('button',{name:'保存全部参数',exact:true})
  await saveSettings.click()
  await page.getByText('参数已保存。',{exact:true}).waitFor()
  assert.ok(await saveSettings.isEnabled())
  assert.deepEqual(await page.evaluate(()=>window.__fixture.bootstrap.config.triggerPlans),['team'])
  assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/jobs').length),0)
  await page.waitForFunction(()=>window.pendingProgress.length===2)
  await page.evaluate(()=>window.pendingProgress[1]('fail'))
  await page.getByText(/任务进度刷新失败，将自动重试/).waitFor()
  await page.evaluate(()=>window.pendingProgress[0]('stale'))
  await editCooldown.fill('18')
  await page.getByRole('button',{name:'重试读取账户'}).click()
  await page.getByText('正在读取账户列表…').waitFor({state:'hidden'})
  assert.equal(await editCooldown.inputValue(),'18')
  assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/bootstrap').length),1)
  await page.getByRole('button',{name:'日志触发',exact:true}).click()
  assert.ok(await page.getByLabel('日志触发订阅筛选',{exact:true}).isEnabled())
  await page.getByRole('button',{name:'检测历史',exact:true}).click()
  await page.getByRole('button',{name:'报告',exact:true}).first().waitFor()
  await page.waitForFunction(()=>window.pendingProgress.length===3)
  await page.evaluate(()=>window.pendingProgress[2]('recover'))
  await page.getByText(/任务进度刷新失败/).waitFor({state:'hidden'})

  // Retrying a failed bootstrap keeps the independently loaded account list.
  await page.goto('http://plugin.test/?retry-config')
  await page.getByText('user@example.com',{exact:true}).first().waitFor()
  const accountsCalls=await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/accounts').length)
  await page.getByRole('button',{name:'重试读取配置'}).click()
  await page.getByRole('button',{name:'参数配置',exact:true}).click()
  await saveSettings.waitFor()
  assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/accounts').length),accountsCalls)

  // Deliver stale directory and report responses only after their replacements.
  await page.goto('http://plugin.test/?account-race')
  const releaseSnapshot=()=>page.evaluate(async()=>{
    window.releaseSnapshot()
    window.releaseSnapshot=null
    await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))
  })
  const raceRow=page.getByRole('row').filter({hasText:'user@example.com'})
  await raceRow.getByText('已停用',{exact:true}).waitFor({timeout:5000})
  await releaseSnapshot()
  assert.equal(await raceRow.locator('.account-status').innerText(),'已停用')
  await page.evaluate(()=>{window.holdNext='api/accounts'})
  await page.getByRole('button',{name:'刷新账户',exact:true}).click()
  await page.waitForFunction(()=>!!window.releaseSnapshot)
  await raceRow.getByRole('button',{name:'移回正常',exact:true}).click()
  await raceRow.getByText('测试组',{exact:true}).waitFor({timeout:5000})
  await releaseSnapshot()
  assert.equal(await raceRow.locator('.group-pill').innerText(),'测试组')

  await raceRow.getByRole('button',{name:'报告',exact:true}).click()
  await page.getByRole('button',{name:'刷新报告',exact:true}).waitFor()
  await page.evaluate(()=>{
    const f=window.__fixture
    window.holdNext='api/report'
    f.bootstrap.jobs[0].groupState=f.report.groupState='moved'
    f.revision++
    document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.waitForFunction(()=>!!window.releaseSnapshot)
  await page.evaluate(()=>{window.__fixture.report.accountName='重新读取的账户名称'})
  await page.getByRole('button',{name:'刷新报告',exact:true}).click()
  await page.getByText('重新读取的账户名称',{exact:true}).waitFor()
  await releaseSnapshot()
  assert.equal(await page.locator('.rpt-who-text b').innerText(),'重新读取的账户名称')
  await page.goto('http://plugin.test/?passive-report')
  await page.getByRole('button',{name:'检测历史',exact:true}).click()
  for (const [width,transport,reason,sample,safety,display] of [
    [1440,'HTTP','Safety 缺失','缺失','无','未返回'],
    [390,'HTTP','Safety 已关闭','0.98','false','已关闭'],
    [320,'WebSocket','top_p 命中','0.98','无','不适用'],
  ]) {
    await page.setViewportSize({width,height:940})
    await page.evaluate(({transport,reason,sample,safety})=>{
      const report=window.__fixture.report
      report.source='passive'
      report.trigger={code:transport+' · '+reason,requestId:'req-observation-1234',observedAt:Date.now()-60000,
        message:['上游模型 gpt-6.3-astra',transport,reason,'top_p = '+sample,'Safety Buffering = '+safety].join(' · ')}
    },{transport,reason,sample,safety})
    await page.getByRole('button',{name:'报告',exact:true}).first().click()
    const detail=page.getByRole('region',{name:'触发来源',exact:true})
    await detail.getByText(reason,{exact:true}).waitFor()
    assert.deepEqual(await detail.locator('.signals dd').allTextContents().then(values=>values.map(v=>v.trim())),[sample,display])
    assert.ok(await detail.evaluate(el=>el.scrollWidth<=el.clientWidth+1))
    await detail.screenshot({path:resolve(shots,'observation-'+width+'.png'),animations:'disabled'})
    await page.keyboard.press('Escape')
    await detail.waitFor({state:'hidden'})
  }
  await page.setViewportSize({width:1440,height:1050})
  await page.getByRole('button',{name:'请求观测',exact:true}).click()
  const list=page.getByRole('region',{name:'账户观测列表'})
  await list.waitFor()
  assert.equal(await list.locator('article').count(),20)
  assert.deepEqual((await list.locator('.captions span').allTextContents()).slice(2,4),['请求数','协议'])
  const requests=list.locator('.request-count').first()
  assert.equal(await requests.textContent(),'123/120/3')
  assert.equal(await requests.getAttribute('aria-label'),'总请求数 123，正常 120，异常 3')
  assert.deepEqual(await requests.locator('span').evaluateAll(nodes=>nodes.map(n=>getComputedStyle(n).color)),
    await page.evaluate(()=>['--label-2','--green-text','--red-text'].map(name=>{
      const el=document.createElement('span');el.style.color='var('+name+')';document.body.append(el)
      const color=getComputedStyle(el).color;el.remove();return color
    })))
  await list.locator('.row').first().click()
  await list.getByText('request-passive',{exact:true}).waitFor()
  await list.getByText('WS 只看 top_p，不检查安全缓冲。',{exact:true}).first().waitFor()
  for (const width of [1440,1100,840,390,320]) {
    await page.setViewportSize({width,height:900})
    assert.ok(await requests.isVisible())
    assert.ok(await requests.evaluate(el=>el.getBoundingClientRect().right<=el.nextElementSibling.getBoundingClientRect().left))
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'observations overflow at '+width)
    await page.screenshot({path:resolve(shots,'requests-'+width+'.png'),animations:'disabled'})
  }
  await page.evaluate(()=>{for(const [k,v] of Object.entries(window.__fixture.themes.dark))document.documentElement.style.setProperty(k,v);window.codexProxyPlugin.theme='dark';window.dispatchEvent(new Event('codex-proxy-themechange'))})
  await page.emulateMedia({reducedMotion:'reduce'})
  await page.setViewportSize({width:390,height:900})
  const segment=page.getByRole('group',{name:'观测状态'})
  await segment.getByRole('button',{name:/^未命中/}).click()
  assert.equal(await list.locator('article').count(),1)
  await list.locator('.row').click()
  await list.locator('.details').getByText('已开启',{exact:true}).waitFor()
  await list.getByText('top_p 由客户端指定，不参与判断。').waitFor()
  assert.equal(await list.locator('.drawer').evaluate(el=>getComputedStyle(el).transitionDuration),'0s')
  await page.screenshot({path:resolve(shots,'requests-dark.png'),animations:'disabled'})
  await segment.getByRole('button',{name:/^其他/}).click()
  assert.deepEqual(await list.locator('.result').allTextContents(),['旧观测','范围外'])
  await segment.getByRole('button',{name:/^命中/}).click()
  await page.getByLabel('筛选被动观测').fill('request-passive')
  await list.locator('.row').click()
  await page.getByRole('button',{name:'清除这条观测'}).click()
  await page.getByRole('button',{name:'确认清除观测'}).click()
  await page.getByText('没有找到匹配的记录。').waitFor()
  await page.getByRole('button',{name:'清除筛选'}).click()
  await page.getByRole('button',{name:'刷新观测'}).click()
  await list.getByText('request-passive',{exact:true}).waitFor({state:'attached'})
  await page.emulateMedia({reducedMotion:'no-preference'})
  await page.setViewportSize({width:1440,height:1050})
  await page.goto('http://plugin.test/?migration')
  await page.getByRole('button',{name:'核对降智处理'}).click()
  await page.getByText(/旧计划已改用全局检测参数。确认降智后自动移组当前关闭/).waitFor()
  for (const width of [1440,390,320]) {
    await page.setViewportSize({width,height:900})
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth))
    await page.screenshot({path:resolve(shots,'migration-'+width+'.png'),animations:'disabled',fullPage:true})
  }
  await page.getByRole('button',{name:'已核对，保存后不再提示'}).click()
  await page.getByRole('button',{name:'保存全部参数'}).click()
  await page.waitForFunction(()=>window.__fixture.bootstrap.config.reviewScheduleActions===false)
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.autoMoveGroup),false)
  await page.setViewportSize({width:1440,height:1050})
  await page.goto('http://plugin.test/?group-badges')
  const groupBadges=page.locator('tbody tr').first().locator('.tag-list .group-pill')
  await groupBadges.last().waitFor()
  assert.deepEqual(await groupBadges.allTextContents(),['测试组','降智隔离组'])
  assert.match(await groupBadges.first().getAttribute('class'),/\btest-group\b/)
  assert.match(await groupBadges.last().getAttribute('class'),/\btone-danger\b/)
  for (const viewport of [{width:1440,height:1050},{width:390,height:780}]) {
    await page.setViewportSize(viewport)
    const [first,last]=await groupBadges.evaluateAll(nodes=>nodes.map(node=>node.getBoundingClientRect().toJSON()))
    assert(first.y===last.y && first.right<=last.left,`group badges not side by side at ${viewport.width}px`)
  }
  await page.setViewportSize({width:1440,height:1050})
  await page.goto('http://plugin.test/')
  await page.getByRole('textbox',{name:'搜索账户',exact:true}).waitFor()
  await page.getByText('未降智',{exact:true}).first().waitFor()
  assert.equal(await page.getByText('未命中降智规则',{exact:true}).count(),0)
  assert.match(await page.getByLabel('每页条数',{exact:true}).innerText(),/100 条\/页/)
  assert.equal(await page.locator('tbody .identity b').count(),fixture.accounts.length)
  assert.equal(await page.locator('.app-title, .app-mark').count(),0)
  const planBadges=page.locator('tbody .plan-pill')
  const originalPlans=await planBadges.allTextContents()
  const checkPlanColors=async()=>{
    const colors=await planBadges.evaluateAll(nodes=>Object.fromEntries(nodes.map(n=>[n.textContent,getComputedStyle(n).backgroundColor])))
    assert.equal(new Set(Object.values(colors)).size,4)
    for(const [plan,color] of [['team','orange'],['plus','blue'],['free','cyan']]) {
      const expected=await page.evaluate(color=>{
        const el=document.createElement('span')
        el.style.backgroundColor='var(--z-color-'+color+'-container-strong)'
        document.body.append(el)
        const value=getComputedStyle(el).backgroundColor
        el.remove()
        return value
      },color)
      assert.equal(colors[plan],expected)
    }
  }
  await checkPlanColors()
  const sortBy=label=>page.locator('.account-table th button').filter({hasText:label}).click()
  await sortBy('订阅')
  assert.deepEqual([...new Set(await planBadges.allTextContents())],['team','free','plus','pro'])
  await sortBy('订阅')
  assert.deepEqual([...new Set(await planBadges.allTextContents())],['pro','plus','free','team'])
  await sortBy('订阅')
  assert.deepEqual(await planBadges.allTextContents(),originalPlans)
  await sortBy('分组')
  const groupLabels=await page.locator('tbody .tag-list').allTextContents()
  assert.deepEqual(groupLabels,[...groupLabels].sort(new Intl.Collator('zh-CN').compare))
  await sortBy('分组')
  await sortBy('分组')
  // A finished verdict is a single pill; a message that only repeats it is hidden.
  const testedRow=page.locator('tbody tr').filter({hasText:'user@example.com'})
  assert.equal(await testedRow.getByText('未降智',{exact:true}).count(),1)
  assert.equal(await testedRow.locator('.live-progress').count(),0)
  assert.match(await testedRow.locator('.cand-inline').innerText(),new RegExp(`${topModel}\\s+${topPercent}`))
  assert.match(await testedRow.locator('.cell-time').getAttribute('title'),/\d{4}\/\d{1,2}\/\d{1,2} \d{2}:\d{2}:\d{2}/)
  assert.equal(await testedRow.locator('.detection-source').innerText(),'手动')
  // Request-log trigger status follows bootstrap and every progress poll.
  assert.deepEqual(await page.locator('.trigger-tile .code-chip').allTextContents(),['server_is_overloaded'])
  await page.evaluate(()=>{
    const f=window.__fixture
    f.bootstrap.errorTrigger={enabled:true,codes:[503,429],since:Date.now()-60000,checkedAt:Date.now()-20000,error:null,matchedAt:Date.now()-180000,matchedAccount:'user@example.com',matchedCode:503,matchedTotal:2}
    document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.locator('.trigger-tile').filter({hasText:'累计触发 2 次'}).waitFor({timeout:2500})
  const triggerText=(await page.locator('.trigger-tile').innerText()).replace(/\s+/g,' ')
  assert.match(triggerText,/监听中/);assert.match(triggerText,/503 429/);assert.match(triggerText,/最近触发 \d{2}:\d{2}/)
  assert.doesNotMatch(triggerText,/最近检查/)
  assert.match(triggerText,/user@example.com HTTP 503/)
  await page.evaluate(()=>{Object.assign(window.__fixture.bootstrap.errorTrigger,{passive:true,matchedCode:'WebSocket · top_p 命中'});document.dispatchEvent(new Event('visibilitychange'))})
  await page.locator('.hit-field').filter({hasText:/^top_p$/}).waitFor({timeout:2500})
  await page.locator('.trigger-tile').screenshot({path:resolve(shots,'trigger-passive.png'),animations:'disabled'})
  await page.evaluate(()=>{Object.assign(window.__fixture.bootstrap.errorTrigger,{passive:true,matchedAccount:'a-very-long-account-name+alias@example.com',matchedCode:'server_is_overloaded'});document.dispatchEvent(new Event('visibilitychange'))})
  await page.waitForFunction(()=>document.querySelector('.last-hit')?.title.includes('server_is_overloaded'),undefined,{timeout:2500})
  for(const width of [1440,1100,390]) {
    await page.setViewportSize({width,height:1050})
    const hitBox=await page.locator('.last-hit').evaluate(el=>[el.scrollWidth,el.clientWidth,el.offsetHeight])
    assert.ok(hitBox[0]<=hitBox[1]+1 && hitBox[2]<=32,`hit layout at ${width}: ${hitBox}`)
    await page.locator('.trigger-tile').screenshot({path:resolve(shots,'trigger-'+width+'.png'),animations:'disabled'})
    await page.locator('.last-hit').click()
    const detail=page.getByRole('dialog',{name:'最近命中'})
    await detail.getByText('a-very-long-account-name+alias@example.com',{exact:true}).waitFor()
    await detail.getByText('server_is_overloaded',{exact:true}).waitFor()
    await page.keyboard.press('Escape')
    await detail.waitFor({state:'hidden'})
  }
  await page.setViewportSize({width:1440,height:1050})
  await page.evaluate(()=>{Object.assign(window.__fixture.bootstrap.errorTrigger,{passive:false,matchedAccount:'user@example.com',matchedCode:503});document.dispatchEvent(new Event('visibilitychange'))})
  await page.evaluate(()=>{window.__fixture.bootstrap.errorTrigger.error='读取请求错误日志失败：模拟错误';document.dispatchEvent(new Event('visibilitychange'))})
  await page.locator('.trigger-tile .text-warning').filter({hasText:'读取请求错误日志失败：模拟错误'}).waitFor({timeout:2500})
  assert.match(await page.locator('.trigger-tile').getAttribute('class'),/\btone-warning\b/)
  await page.evaluate(()=>{window.__fixture.bootstrap.errorTrigger.error=null;document.dispatchEvent(new Event('visibilitychange'))})
  await page.locator('.trigger-tile .text-warning').waitFor({state:'detached',timeout:2500})
  assert(await page.evaluate(()=>window.__calls.some(c=>c.path==='api/accounts' && new URLSearchParams(c.query).has('pageSnapshot'))))
  await page.getByLabel('每页条数',{exact:true}).click()
  await page.getByRole('option',{name:'20 条/页',exact:true}).click()
  await page.getByRole('listbox').waitFor({state:'hidden'})
  // Exercise categories against the visible conclusion and latest record.
  await page.evaluate(()=>{
    const f=window.__fixture
    f.resultFilterBackup=structuredClone({jobs:f.bootstrap.jobs,accounts:f.accounts})
    const base=f.bootstrap.jobs[0], cases=[
      [0,'completed','degraded'],[2,'completed','inconclusive'],
      [3,'running','no_match'],[4,'queued','degraded'],[5,'failed','degraded'],
      [6,'interrupted','no_match'],[7,'cancelled','degraded'],
      [8,'completed','suspected'],[9,'completed','low_confidence'],
      [10,'completed','degraded'],[12,'completed','no_match'],[12,'completed','degraded'],
    ]
    f.accounts[10].supported=false
    f.bootstrap.jobs=[...cases.map(([i,status,verdict],n)=>({...base,
      id:`result-filter-${n}`,accountId:f.accounts[i].id,accountName:f.accounts[i].name,
      status,verdict,createdAt:Date.now()-n*1000,disableState:'none',groupState:'none',
    })),base]
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.getByRole('button',{name:'刷新账户',exact:true}).click()
  const chooseResult = async (label, history=false) => {
    await page.getByLabel(history?'历史结论筛选':'检测结果筛选',{exact:true}).click()
    assert.deepEqual(await page.getByRole('option').allTextContents(),['全部检测结果','降智','未降智','其他'])
    await page.getByRole('option',{name:label,exact:true}).click()
    await page.getByRole('listbox').waitFor({state:'hidden'})
  }
  const accountMatches = n => page.getByText(`匹配 ${n} 个`,{exact:false}).waitFor()
  await page.getByRole('button',{name:'下一页',exact:true}).click()
  await chooseResult('降智')
  await accountMatches(1)
  assert.deepEqual(await page.locator('tbody .identity b').allTextContents(),['account-0@example.com'])
  await chooseResult('未降智')
  await accountMatches(2)
  assert.deepEqual((await page.locator('tbody .identity b').allTextContents()).sort(),['account-12@example.com','user@example.com'])
  for(const [label,option] of [['订阅类型筛选','free'],['账户状态筛选','正常'],['账户分组筛选','默认组']]) {
    await page.getByLabel(label,{exact:true}).click()
    await page.getByRole('option',{name:option,exact:true}).click()
    await page.getByRole('listbox').waitFor({state:'hidden'})
  }
  await accountMatches(1)
  await page.getByRole('textbox',{name:'搜索账户',exact:true}).fill('account-12@example.com')
  await page.getByLabel('选择 account-12@example.com',{exact:true}).locator('..').click()
  for(const [label,option] of [['订阅类型筛选','全部订阅'],['账户状态筛选','全部账户状态'],['账户分组筛选','全部分组']]) {
    await page.getByLabel(label,{exact:true}).click()
    await page.getByRole('option',{name:option,exact:true}).click()
    await page.getByRole('listbox').waitFor({state:'hidden'})
  }
  await page.getByRole('textbox',{name:'搜索账户',exact:true}).fill('')
  await chooseResult('其他')
  await accountMatches(40)
  for(const i of [2,3,4,5,6,7,8,9,10,11]) {
    await page.getByRole('textbox',{name:'搜索账户',exact:true}).fill(`account-${i}@example.com`)
    await accountMatches(1)
  }
  await page.getByRole('textbox',{name:'搜索账户',exact:true}).fill('account-2@example.com')
  await page.getByLabel('选择 account-2@example.com',{exact:true}).locator('..').click()
  await page.getByRole('button',{name:'检测所选（2）',exact:true}).waitFor()
  await page.getByRole('button',{name:'清空选择',exact:true}).click()
  await page.getByRole('textbox',{name:'搜索账户',exact:true}).fill('')
  await page.getByRole('button',{name:/^检测队列/}).click()
  await accountMatches(2)
  await chooseResult('降智')
  await accountMatches(1)
  await page.screenshot({path:resolve(shots,'result-filter-accounts.png'),fullPage:true})
  await page.evaluate(()=>{
    const f=window.__fixture
    f.bootstrap.jobs[0].verdict='no_match'
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await accountMatches(0)
  await page.getByText('没有匹配的账户',{exact:true}).waitFor()
  await chooseResult('未降智')
  await accountMatches(3)
  await page.evaluate(()=>{
    const f=window.__fixture
    f.bootstrap.jobs[0].verdict='degraded'
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await accountMatches(2)
  await page.getByRole('button',{name:'确认降智 1',exact:true}).click()
  await accountMatches(1)
  await page.getByRole('button',{name:'清除结果筛选',exact:true}).click()
  await accountMatches(43)
  await page.getByRole('button',{name:'检测历史',exact:true}).click()
  for(const [label,count] of [['降智',3],['未降智',2],['其他',8]]) {
    await chooseResult(label,true)
    await page.getByText(`已选 0 条 · 匹配 ${count} 条`,{exact:false}).waitFor()
    assert.equal(await page.locator('tbody tr').count(),count)
  }
  await page.getByRole('textbox',{name:'搜索历史账户',exact:true}).fill('acct-5')
  await page.getByText('已选 0 条 · 匹配 1 条',{exact:false}).waitFor()
  await page.getByLabel('全选筛选结果（1）',{exact:true}).locator('..').click()
  await page.getByRole('button',{name:'删除所选（1）',exact:true}).waitFor()
  await page.getByRole('button',{name:'清空选择',exact:true}).click()
  await page.getByRole('textbox',{name:'搜索历史账户',exact:true}).fill('')
  await page.screenshot({path:resolve(shots,'result-filter-history.png'),fullPage:true})
  await page.getByRole('button',{name:'清除结论筛选',exact:true}).click()
  await page.evaluate(()=>{
    const f=window.__fixture
    f.bootstrap.jobs=f.resultFilterBackup.jobs;f.accounts=f.resultFilterBackup.accounts
    delete f.resultFilterBackup
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.getByRole('button',{name:'账户检测',exact:true}).click()
  await page.getByRole('button',{name:'刷新账户',exact:true}).click()
  await page.getByText('未降智',{exact:true}).first().waitFor()
  const assertNoUsage = async () => {
    assert.equal(await page.locator('.detection-cost').count(),0)
    assert.doesNotMatch(await page.locator('body').innerText(),/费用|待同步/)
    assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/costs').length),0)
  }
  await assertNoUsage()
  // The complete visual checkbox must fit inside its cell and remain clickable.
  const assertSelectionVisible = async () => {
    const rows = await page.locator('tbody tr').evaluateAll(rows => rows.map(row => {
      const cell=row.querySelector('td'), label=cell?.querySelector('label'), box=label?.querySelector('span')
      if(!cell || !label || !box)return false
      const c=cell.getBoundingClientRect(), b=box.getBoundingClientRect()
      return b.width>=16 && b.height>=16 && b.left>=c.left && b.right<=c.right && b.top>=c.top && b.bottom<=c.bottom
        && (b.bottom>innerHeight || [b.left+1,b.right-1].every(x=>label.contains(document.elementFromPoint(x,b.top+b.height/2))))
    }))
    assert(rows.length>0 && rows.every(Boolean),'account selection checkbox is clipped or covered')
  }
  await assertSelectionVisible()
  for(const [label, tone] of [['正常','tone-success'],['异常','tone-danger'],['额度耗尽','tone-warning'],['限流','tone-warning'],['已停用','tone-neutral']]) {
    const badge=page.locator('.account-status').filter({hasText:label}).first()
    assert.match(await badge.getAttribute('class'),new RegExp(`\\b${tone}\\b`))
  }
  await page.getByRole('textbox',{name:'搜索账户',exact:true}).fill('user@example.com')
  await page.getByText('匹配 1 个',{exact:false}).waitFor()
  await page.getByLabel('选择 user@example.com',{exact:true}).locator('..').click()
  await page.getByRole('button',{name:'检测所选（1）'}).click()
  await page.getByRole('dialog',{name:'开始账户检测',exact:true}).getByText('user@example.com',{exact:true}).waitFor()
  await page.screenshot({path:resolve(shots,'confirm.png'),animations:'disabled'})
  await page.getByRole('button',{name:'加入检测队列',exact:true}).click()
  await page.getByText('检测任务已保存，已请求立即执行。').waitFor()
  assert.deepEqual(await page.evaluate(()=>window.__calls.filter(c=>['api/submit','api/dispatch'].includes(c.path)).map(c=>[c.method,c.path])),[['POST','api/submit'],['POST','api/dispatch']])
  assert.equal(await page.evaluate(()=>window.__randomUuidFallback),true)
  await page.getByRole('textbox',{name:'搜索账户',exact:true}).fill('')
  await page.screenshot({path:resolve(shots,'accounts.png'),fullPage:true})
  // Exercise a real dropdown, not only the text search.
  await page.getByLabel('订阅类型筛选',{exact:true}).click()
  await page.getByRole('option',{name:'pro',exact:true}).click()
  await page.getByRole('listbox').waitFor({state:'hidden'})
  await page.getByText('匹配 11 个',{exact:false}).waitFor()
  await page.getByRole('button',{name:'参数配置',exact:true}).click()
  await page.getByRole('button',{name:'保存全部参数',exact:true}).waitFor()
  async function toggleOptions(label, options) {
    await page.getByLabel(label,{exact:true}).click()
    for(const name of options) await page.getByRole('option',{name,exact:true}).click()
    await page.keyboard.press('Escape')
    await page.getByRole('listbox').waitFor({state:'hidden'})
  }
  assert.deepEqual(await page.locator('.section-nav .nav-group h3').allTextContents(),['检测进程','触发方式','插件管理'])
  const sections = {request:'检测请求',rules:'降智检测',actions:'降智处理',manual:'手动触发',passive:'被动检测',trigger:'日志触发',schedule:'定时检测',bank:'指纹库',backup:'配置备份'}
  async function selectSection(key) {
    const nav=page.getByRole('navigation',{name:'参数分区'})
    await nav.getByRole('button',{name:sections[key],exact:true}).click()
    assert.equal(await nav.locator('[aria-current]').innerText(),sections[key])
    const panel=page.locator('.section-list > section:visible')
    assert.equal(await panel.count(),1)
    assert.ok(await panel.evaluate((el,key)=>el.classList.contains(key) && el===document.activeElement &&
      el.getBoundingClientRect().top >= document.querySelector('.savebar').getBoundingClientRect().bottom,key),key)
  }
  await page.locator('section.request').waitFor()
  assert.doesNotMatch(await page.locator('.settings').innerText(),/共用一个检测进程|发送探测请求所用/)
  const cooldown=page.getByRole('spinbutton',{name:'检测冷却时间（分钟）',exact:true})
  await cooldown.fill('5')
  assert.equal(await page.getByRole('switch',{name:'手动检测前弹出确认窗口'}).count(),0)
  await selectSection('manual')
  assert.equal(await page.getByRole('switch',{name:'手动检测前弹出确认窗口'}).isChecked(),true)
  await selectSection('passive')
  assert.equal(await page.getByText('连续降智阈值').count(),0)
  assert.doesNotMatch(await page.locator('section.passive').innerText(),/每项可多选|复测使用「检测请求」|分钟内只排队一次/)
  assert.equal(await page.locator('.legacy-ws').count(),0)
  const help=page.getByRole('button',{name:'使用说明',exact:true})
  const guide=page.getByRole('dialog',{name:'被动检测使用说明',exact:true})
  const enabled=page.getByRole('switch',{name:'启用被动检测',exact:true})
  const savedBeforeGuide=await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/config').length)
  for(const width of [1440,390]) {
    await page.setViewportSize({width,height:780})
    const [button,control]=await Promise.all([help.boundingBox(),enabled.boundingBox()])
    assert.ok(button.x+button.width<=control.x && Math.abs(button.y-control.y)<16)
    await help.click()
    const matrix=guide.getByRole('table',{name:'默认降智检测矩阵'})
    await matrix.waitFor()
    await page.waitForTimeout(350)
    assert.equal(await matrix.locator('tbody tr').count(),8)
    assert.deepEqual(await matrix.locator('tbody tr').nth(6).locator('td').allTextContents(),['top_p 接近 0.98','复测','跳过'])
    assert.ok(await guide.evaluate(el=>el.scrollWidth<=el.clientWidth+1 && el.getBoundingClientRect().bottom<=window.innerHeight+1))
    await matrix.scrollIntoViewIfNeeded()
    await page.screenshot({path:resolve(shots,'passive-help-'+width+'.png')})
    if(width===390) await page.keyboard.press('Escape')
    else await guide.getByRole('button',{name:'知道了'}).click()
    await guide.waitFor({state:'hidden'})
  }
  await page.setViewportSize({width:1440,height:1050})
  assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/config').length),savedBeforeGuide)
  assert.equal(await enabled.isChecked(),false)
  await page.getByText('启用被动检测',{exact:true}).click()
  await toggleOptions('被动检测订阅筛选',['plus','pro'])
  await toggleOptions('被动检测分组筛选',['未分组','测试组'])
  assert.equal(await page.getByLabel('HTTP top_p 1',{exact:true}).inputValue(),'0.98')
  assert.equal(await page.getByLabel('WS top_p 3',{exact:true}).inputValue(),'')
  await page.getByRole('button',{name:'添加模型',exact:true}).click()
  await page.getByLabel('上游模型 5',{exact:true}).fill('custom-upstream')
  await toggleOptions('HTTP 安全缓冲 5',['关闭时复测'])
  await page.getByLabel('HTTP top_p 5',{exact:true}).fill('')
  await page.getByLabel('WS top_p 5',{exact:true}).fill('0.93')
  assert.equal(await list.count(),0)
  assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/passive').length),0)
  for (const width of [1440,390]) {
    await page.setViewportSize({width,height:900})
    assert.ok(await page.locator('section.passive').evaluate(el=>el.scrollWidth<=el.clientWidth+1))
    await page.screenshot({path:resolve(shots,'passive-'+width+'.png'),fullPage:true})
  }
  await page.setViewportSize({width:1440,height:1050})
  await selectSection('trigger')
  assert.equal(await cooldown.count(),0)
  await toggleOptions('日志触发订阅筛选',['team','free'])
  await toggleOptions('日志触发分组筛选',['测试组','降智隔离组'])
  assert.equal(await page.getByText('检测前移入待测试分组',{exact:true}).count(),0)
  await selectSection('actions')
  await page.getByText('检测前移入待测试分组',{exact:true}).click()
  await toggleOptions('待测试分组',['测试组'])
  await page.getByText(/移组成功后才发送请求/).waitFor()
  await page.getByText('未降智时自动移回',{exact:true}).click()
  // The setting is a multi-select: drop the fixture's 测试组, which is also the pending group.
  await toggleOptions('正常分组',['测试组','正常组'])
  const autoReturn=page.getByRole('radiogroup',{name:'自动移回目标'})
  const manualReturn=page.getByRole('radiogroup',{name:'手动移回目标'})
  await autoReturn.getByText('移回原分组',{exact:true}).click()
  assert.ok(await manualReturn.getByRole('radio',{name:'移回正常分组'}).isChecked())
  await manualReturn.getByText('移回原分组',{exact:true}).click()
  await page.getByText(/按账户恢复原分组/).waitFor()
  for(const width of [320,390,1440]) {
    await page.setViewportSize({width,height:1050})
    assert.ok(await page.locator('section.actions').evaluate(el=>el.scrollWidth<=el.clientWidth+1))
  }
  await page.screenshot({path:resolve(shots,'actions.png'),fullPage:true,animations:'disabled'})
  await selectSection('schedule')
  await page.getByRole('button',{name:'编辑',exact:true}).click()
  await toggleOptions('定时订阅筛选',['plus','pro'])
  await toggleOptions('定时分组筛选',['未分组','测试组'])
  await selectSection('rules')
  const method=page.getByRole('group',{name:'检测方法',exact:true})
  const audio=method.getByRole('checkbox',{name:'音频检测'})
  const fingerprint=method.getByRole('checkbox',{name:'指纹检测'})
  const topP=method.getByRole('checkbox',{name:'top_p 检测',exact:true})
  const fingerprintModel=page.getByRole('textbox',{name:'指纹检测模型',exact:true})
  const toggleMethod=async control=>control.locator('..').click()
  assert.ok(await fingerprint.isChecked() && await fingerprint.isDisabled())
  await method.getByText(/10 ms 的 demo.wav/).waitFor()
  await method.getByText(/上游返回 0.98 计为命中/).waitFor()
  assert.equal(await method.getByText('gpt-6.3-astra',{exact:true}).count(),2)
  const fingerSection=page.getByText('指纹检测参数',{exact:true})
  const commonSection=page.getByText('通用设置',{exact:true})
  assert.equal(await page.locator('.rule-fold[open]').count(),0)
  await method.getByText(/10 ms 的 demo.wav/).click()
  assert.ok(await audio.isChecked() && await fingerprint.isChecked())
  await fingerprint.press('Space')
  assert.equal(await fingerprint.isChecked(),false)
  await fingerSection.click()
  await commonSection.click()
  await page.getByText('降智判定规则',{exact:true}).waitFor()
  await page.getByText('低置信度额外复测次数',{exact:true}).waitFor()
  await page.getByText('每轮挑战数',{exact:true}).waitFor()
  await page.getByText('连续确认轮数',{exact:true}).waitFor()
  await page.getByRole('button',{name:'读取目录',exact:true}).click()
  await toggleOptions('模型目录',['gpt-5.6-luna'])
  assert.equal(await fingerprintModel.inputValue(),'gpt-5.6-luna')
  await fingerprintModel.fill('my-fingerprint')
  await method.getByText('my-fingerprint',{exact:true}).waitFor()
  assert.equal(await method.getByText('gpt-6.3-astra',{exact:true}).count(),2)
  assert.equal(await fingerprint.isChecked(),false)
  await page.screenshot({path:resolve(shots,'audio-settings.png'),fullPage:true})
  await fingerSection.click()
  assert.equal(await fingerprintModel.isVisible(),false)
  assert.ok(await page.getByText('连续确认轮数',{exact:true}).isVisible())
  await commonSection.click()
  assert.equal(await page.locator('.rule-fold[open]').count(),0)
  await selectSection('request')
  assert.equal(await cooldown.inputValue(),'5')
  assert.equal(await fingerprintModel.count(),0)
  await page.getByRole('button',{name:'设置指纹模型',exact:true}).click()
  assert.ok(await fingerprintModel.evaluate(el=>document.activeElement===el))
  assert.equal(await fingerprintModel.inputValue(),'my-fingerprint')
  await commonSection.click()
  await topP.locator('../..').click({position:{x:6,y:6}})
  assert.ok(await topP.isChecked())
  await toggleMethod(audio)
  assert.ok(await topP.isChecked() && await topP.isDisabled())
  await toggleOptions('确认降智前的复检方法',['指纹检测'])
  assert.equal(await fingerprint.isChecked(),false)
  await page.getByRole('button',{name:'保存全部参数',exact:true}).click()
  await page.waitForFunction(()=>window.__fixture.bootstrap.config.detectionMethod==='top_p')
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.passive.enabled),true)
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.confirmationMethod),'fingerprint')
  assert.equal(await fingerprintModel.inputValue(),'my-fingerprint')
  assert.equal(await fingerprint.isChecked(),false)
  await method.getByText('复检',{exact:true}).waitFor()
  for(const width of [1440,390,320]) {
    await page.setViewportSize({width,height:840})
    assert.ok(await method.evaluate(el=>el.scrollWidth<=el.clientWidth+1))
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth))
    await page.locator('.detection-method-field').screenshot({path:resolve(shots,'top-p-'+width+'.png')})
  }
  await page.setViewportSize({width:1440,height:1050})
  await toggleOptions('确认降智前的复检方法',['不要求额外复检'])
  await toggleMethod(fingerprint)
  await toggleMethod(topP)
  for(const [label,value] of [['低置信度复测阈值（%）','20'],['降智判定阈值（%）','90'],['连续确认轮数','1'],['低置信度额外复测次数','1'],['失败后重试（次）','4'],['复测与失败重试间隔（秒）','10']]) {
    assert.equal(await page.getByRole('spinbutton',{name:new RegExp('^'+label.replace(/[()%]/g,'\\$&'))}).inputValue(),value)
  }
  await page.getByText('每账号保留检测记录数',{exact:false}).waitFor()
  await selectSection('actions')
  await page.getByLabel('确认降智后自动关闭该账户调度',{exact:true}).locator('..').click()
  await page.getByLabel('确认降智后移入指定分组',{exact:true}).locator('..').click()
  await page.getByLabel('降智目标分组',{exact:true}).click()
  await page.getByRole('option',{name:'降智隔离组',exact:true}).click()
  await selectSection('request')
  const timeout=page.getByRole('spinbutton',{name:/^单次请求超时（秒）/})
  assert.equal(await timeout.inputValue(),'120')
  assert.equal(await timeout.getAttribute('max'),null)
  const parallel=page.getByRole('spinbutton',{name:/^并行检测数（批内同时探测账户数）/})
  assert.equal(await parallel.inputValue(),'4')
  assert.equal(await parallel.getAttribute('min'),'1')
  assert.equal(await parallel.getAttribute('max'),'16')
  await selectSection('rules')
  const failureRetries=page.getByRole('spinbutton',{name:'失败后重试（次）',exact:true})
  assert.equal(await failureRetries.getAttribute('min'),'0')
  assert.equal(await failureRetries.getAttribute('max'),'99')
  await failureRetries.fill('99')
  await page.getByLabel('请求被拒绝后的处理',{exact:true}).click()
  await page.getByRole('option',{name:'停止该账户调度',exact:true}).click()
  await selectSection('request')
  await timeout.fill('3600')
  await selectSection('rules')
  await fingerprintModel.fill('custom-request-model')
  await page.getByRole('button',{name:'保存全部参数',exact:true}).click()
  await page.getByText('参数已保存。',{exact:true}).waitFor()
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.requestModel),'custom-request-model')
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.timeoutSeconds),3600)
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.failureRetries),99)
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.requestRejectedAction),'disable')
  const passive=await page.evaluate(()=>window.__fixture.bootstrap.config.passive)
  assert.equal(passive.enabled,true)
  assert.deepEqual(passive.plans,['plus','pro'])
  assert.deepEqual(passive.groups,['__ungrouped__','group-test'])
  assert.deepEqual(passive.rules[4],{model:'custom-upstream',safety:'disabled',httpTopP:null,wsTopP:0.93})
  assert.equal(await page.evaluate(()=>'triggerWs' in window.__fixture.bootstrap.config),false)
  assert.deepEqual(await page.evaluate(()=>window.__fixture.bootstrap.config.triggerPlans),['team','free'])
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.autoRestore),true)
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.restoreOriginal),true)
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.manualRestoreOriginal),true)
  assert.deepEqual(await page.evaluate(()=>window.__fixture.bootstrap.config.normalGroupIds),['group-normal'])
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.pendingGroupId),'group-test')
  assert.deepEqual(await page.evaluate(()=>window.__fixture.bootstrap.config.triggerGroups),['group-test','group-degraded'])
  assert.deepEqual(await page.evaluate(()=>window.__fixture.bootstrap.config.schedules[0].schedule.filter.groups),['__ungrouped__','group-test'])
  assert.deepEqual(await page.evaluate(()=>window.__fixture.bootstrap.config.schedules[0].schedule.filter.plans),['plus','pro'])
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.schedules[0].schedule.filter.plan),'')
  await selectSection('request')
  await timeout.fill('0')
  await selectSection('rules')
  await failureRetries.fill('0')
  await page.getByRole('button',{name:'保存全部参数',exact:true}).click()
  await page.waitForFunction(()=>window.__fixture.bootstrap.config.timeoutSeconds===0)
  assert.equal(await failureRetries.inputValue(),'0')
  await selectSection('request')
  await timeout.fill('120')
  await page.getByRole('button',{name:'保存全部参数',exact:true}).click()
  await page.waitForFunction(()=>window.__fixture.bootstrap.config.timeoutSeconds===120)
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.autoDisable),true)
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.autoMoveGroup),true)
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.targetGroupId),'group-degraded')
  // Download saved values even while the form has unsaved edits.
  await selectSection('rules')
  await fingerprintModel.fill('unsaved-model')
  await selectSection('backup')
  const [download]=await Promise.all([page.waitForEvent('download'),page.getByRole('button',{name:'导出配置',exact:true}).click()])
  assert.equal(download.suggestedFilename(),'modeltrace-health-config.json')
  const backup=JSON.parse(await readFile(await download.path(),'utf8'))
  assert.equal(backup.config.requestModel,'custom-request-model')
  assert.equal(backup.format,'modeltrace-health-config')
  assert.equal(backup.config.failureRetries,0)
  assert.equal(backup.config.requestRejectedAction,'disable')
  assert.deepEqual(backup.config.triggerPlans,['team','free'])
  assert.deepEqual(backup.config.triggerGroups,['group-test','group-degraded'])
  assert.deepEqual(backup.config.schedules[0].schedule.filter.groups,['__ungrouped__','group-test'])
  const saveCalls=await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/config').length)
  // A legacy group appears selected and stays cleared after deselection and save.
  delete backup.config.triggerPlans
  delete backup.config.triggerGroups
  backup.config.schedule=backup.config.schedules[0].schedule
  delete backup.config.schedules
  delete backup.config.schedule.filter.groups
  backup.config.schedule.filter.group='group-test'
  backup.config.requestModel='restored-model';backup.config.confirmationRounds=3
  await page.getByLabel('配置文件',{exact:true}).setInputFiles({name:'backup.json',mimeType:'application/json',buffer:Buffer.from(JSON.stringify(backup))})
  await page.getByText('配置已载入表单，请核对计量 Key、目标分组和定时范围，再保存。',{exact:true}).waitFor()
  await selectSection('rules')
  assert.equal(await fingerprintModel.inputValue(),'restored-model')
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.config.requestModel),'custom-request-model')
  assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/config').length),saveCalls)
  await selectSection('schedule')
  await page.getByRole('button',{name:'编辑',exact:true}).click()
  await page.getByLabel('定时分组筛选',{exact:true}).getByText('测试组',{exact:true}).waitFor()
  await toggleOptions('定时分组筛选',['测试组'])
  await selectSection('rules')
  await page.getByRole('button',{name:'使用默认规则',exact:true}).click()
  await selectSection('trigger')
  assert.equal(await page.getByRole('textbox',{name:'触发错误码',exact:true}).inputValue(),'server_is_overloaded')
  await selectSection('rules')
  assert.equal(await page.getByRole('spinbutton',{name:'连续确认轮数',exact:true}).inputValue(),'1')
  assert.equal(await failureRetries.inputValue(),'4')
  await page.getByLabel('请求被拒绝后的处理',{exact:true}).getByText('保留账户调度，下次继续自动检测',{exact:true}).waitFor()
  await page.getByRole('button',{name:'保存全部参数',exact:true}).click()
  await page.waitForFunction(()=>window.__fixture.bootstrap.config.requestModel==='restored-model')
  const restored=await page.evaluate(()=>window.__fixture.bootstrap.config)
  assert.equal(restored.triggerCooldownMinutes,5)
  assert.equal(restored.schedules[0].schedule.filter.group,'')
  assert.deepEqual(restored.schedules[0].schedule.filter.groups,[])
  assert.deepEqual(restored.triggerGroups,[])
  assert.deepEqual(restored.triggerPlans,[])
  await selectSection('schedule')
  await page.getByRole('button',{name:'复制',exact:true}).click()
  await page.getByRole('textbox',{name:'计划名称'}).fill('隔离组复测')
  await page.getByLabel('优先级',{exact:true}).fill('10')
  assert.equal(await page.locator('.plan-tab').count(),0)
  assert.equal(await page.getByText('未降智时自动移回',{exact:true}).count(),0)
  await selectSection('rules')

  await toggleMethod(audio)
  await toggleMethod(topP)
  await page.getByRole('button',{name:'上移音频检测',exact:true}).click()
  await page.getByRole('button',{name:'上移top_p 检测',exact:true}).click()
  await toggleOptions('确认降智前的复检方法',['top_p 检测'])
  await selectSection('schedule')
  await page.getByRole('button',{name:'保存全部参数',exact:true}).click()
  await page.waitForFunction(()=>window.__fixture.bootstrap.config.schedules?.length===2)
  const plans=await page.evaluate(()=>window.__fixture.bootstrap.config.schedules)
  assert.notEqual(plans[0].id,plans[1].id)
  assert.ok(plans.every(p=>!('autoRestore' in p)))
  assert.ok(plans.every(p=>!('detection' in p)))
  const shared=await page.evaluate(()=>window.__fixture.bootstrap.config)
  assert.deepEqual(shared.detectionMethods,['audio','top_p','fingerprint'])
  assert.equal(shared.confirmationMethod,'top_p')
  assert.deepEqual(shared.normalGroupIds,['group-normal'])
  assert.equal(await page.locator('.plan-card').filter({hasText:'音频检测 → top_p 检测 → 指纹检测'}).count(),2)
  assert.equal(plans[1].priority,10)
  assert.equal(plans[1].schedule.enabled,false)
  const copy=page.getByRole('article',{name:'隔离组复测'})
  await page.getByText('参数已保存。',{exact:true}).waitFor({state:'hidden'})
  await page.screenshot({path:resolve(shots,'schedules.png'),animations:'disabled'})
  await page.setViewportSize({width:390,height:844})
  assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth))
  await page.getByRole('button',{name:'新建计划'}).click()
  await page.getByRole('textbox',{name:'计划名称'}).fill('新建移动端计划')
  assert.equal(await page.getByRole('button',{name:'从全局复制检测参数'}).count(),0)
  assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth))
  await page.getByRole('button',{name:'返回计划列表'}).click()
  const mobilePlan=page.getByRole('article',{name:'新建移动端计划'})
  await mobilePlan.getByText('删除',{exact:true}).click()
  await mobilePlan.getByText('确认删除',{exact:true}).click()
  await page.setViewportSize({width:1440,height:1050})
  await copy.getByText('立即执行',{exact:true}).click()
  await page.waitForFunction(()=>window.__calls.some(c=>c.path==='api/schedules/run'))
  await copy.getByText('删除',{exact:true}).click()
  await copy.getByText('确认删除',{exact:true}).click()
  await page.getByRole('button',{name:'保存全部参数',exact:true}).click()
  await page.waitForFunction(()=>window.__fixture.bootstrap.config.schedules?.length===1)

  await selectSection('backup')
  await page.getByLabel('配置文件',{exact:true}).setInputFiles({name:'bad.json',mimeType:'application/json',buffer:Buffer.from('{bad')})
  await page.getByRole('alert').waitFor()
  await page.getByRole('button',{name:'关闭错误提示',exact:true}).click()
  await selectSection('bank')
  await page.getByRole('button',{name:'检查更新',exact:true}).click()
  await page.getByRole('button',{name:'下载并应用',exact:true}).click()
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.banks.active.commit),'b'.repeat(40))
  await page.getByRole('button',{name:'回退上一版本',exact:true}).click()
  await page.screenshot({path:resolve(shots,'settings.png'),fullPage:true})
  await page.getByRole('button',{name:'检测历史',exact:true}).click()
  await page.evaluate(()=>{const r=window.__fixture.report;r.source='error_code';r.trigger={code:503,requestId:'req-trigger-503',message:'upstream connect error or disconnect/reset before headers',observedAt:Date.now()-120000}})
  await page.getByRole('button',{name:'报告',exact:true}).first().click()
  await page.getByText('配置快照与版本',{exact:true}).waitFor()
  const reportDialog=page.getByRole('dialog',{name:'检测报告',exact:true})
  await reportDialog.waitFor()
  await assertNoUsage()
  const triggerBlock=reportDialog.getByRole('region',{name:'触发来源',exact:true})
  assert.match((await triggerBlock.innerText()).replace(/\s+/g,' '),/触发来源 HTTP 503 2 分钟前观察到 请求 ID req-trigger-503 错误信息 upstream connect error/)
  assert.equal(await reportDialog.locator('.rpt-who .src-pill').innerText(),'日志触发 503')
  assert.equal(await reportDialog.locator('.rpt-verdict .pill').innerText(),'未降智')
  assert.equal(await reportDialog.locator('.rpt-status').count(),0)
  assert.match((await reportDialog.locator('.rpt-verdict').innerText()).replace(/\s+/g,' '),new RegExp(`最高候选 ${topModel} 置信度 ${topPercent}`))
  assert.match(await reportDialog.locator('.prob-row.degraded').innerText(),/gpt-5\.6-luna/)
  const modelCount=await page.evaluate(()=>window.__fixture.report.rounds[0].score.results.length)
  assert.equal(await reportDialog.locator('.prob-row').count(),9)
  await reportDialog.getByRole('button',{name:`显示全部 ${modelCount} 个模型`,exact:true}).click()
  assert.equal(await reportDialog.locator('.prob-row').count(),modelCount)
  await reportDialog.getByRole('button',{name:'收起',exact:true}).click()
  await page.screenshot({path:resolve(shots,'report.png'),fullPage:true,animations:'disabled'})
  await page.keyboard.press('Escape')
  await page.evaluate(()=>{
    const f=window.__fixture
    f.originalReport=structuredClone(f.report)
    f.report.config.reasoningEffort='disabled'
    f.report.rounds[0].score=null
    f.report.bankHash=f.report.bankCommit=null
  })
  await page.getByRole('button',{name:'报告',exact:true}).first().click()
  await reportDialog.getByText('旧版检测记录',{exact:true}).waitFor()
  assert.doesNotMatch(await reportDialog.innerText(),/最高候选|模型排名|置信度|模型概率/)
  await page.keyboard.press('Escape')
  await page.evaluate(()=>{
    const r=window.__fixture.report
    r.config={...window.__fixture.originalReport.config,detectionMethod:'audio',requestModel:'gpt-6.3-astra'}
    r.rounds[0].method='audio'
    r.rounds[0].audio='too_short'
    r.attempts=[{requestId:'req-audio',at:Date.now(),error:null,diagnostics:{audio:'too_short',kind:'audio',receivedBytes:161,elapsedMs:200}}]
  })
  await page.getByRole('button',{name:'报告',exact:true}).first().click()
  await reportDialog.getByText('音频检测依据',{exact:true}).waitFor()
  await reportDialog.getByText('配置快照与版本',{exact:true}).click()
  assert.match(await reportDialog.innerText(),/audio_too_short/)
  assert.match(await reportDialog.innerText(),/demo.wav · 10 ms/)
  assert.doesNotMatch(await reportDialog.innerText(),/旧版检测记录|模型排名|置信度|模型概率/)
  await page.keyboard.press('Escape')
  await page.evaluate(()=>{
    const r=window.__fixture.report
    r.verdict=r.rounds[0].verdict='degraded'
    r.rounds[0].audio='not_detected'
    r.attempts[0].diagnostics={method:'audio',audio:'not_detected',kind:'audio',topP:0.98,
      outputBytes:4,receivedBytes:8806,elapsedMs:1200,budgetMs:60000}
  })
  await page.getByRole('button',{name:'报告',exact:true}).first().click()
  await reportDialog.getByText('音频检测依据',{exact:true}).waitFor()
  assert.match(await reportDialog.innerText(),/模型回复 NONE，未识别到音频附件/)
  await reportDialog.getByText('请求记录（1）',{exact:true}).click()
  assert.match(await reportDialog.innerText(),/正文 4 B · 流数据 8\.6 KB/)
  await page.keyboard.press('Escape')
  await page.evaluate(()=>{
    const f=window.__fixture
    const r=f.report
    r.attempts=f.originalReport.attempts
    r.verdict=f.originalReport.verdict
    r.config={...f.originalReport.config,detectionMethod:'top_p',detectionMethods:['top_p','audio'],confirmationMethod:'audio',requestModel:'gpt-6.3-astra'}
    r.rounds=[{...r.rounds[0],method:'top_p',audio:undefined,topP:0.98,verdict:'degraded'}]
    r.methodResults=[{method:'top_p',confirmation:false,verdict:'degraded',message:'命中降智信号'}]
  })
  await page.getByRole('button',{name:'报告',exact:true}).first().click()
  await reportDialog.getByText('top_p = 0.98',{exact:true}).waitFor()
  await reportDialog.getByText('命中降智信号',{exact:true}).waitFor()
  await page.keyboard.press('Escape')
  await page.evaluate(()=>{window.__fixture.report=window.__fixture.originalReport})
  await page.evaluate(()=>{const r=window.__fixture.report;r.source='manual';delete r.trigger})
  await page.setViewportSize({width:430,height:932})
  await page.getByRole('button',{name:'参数配置',exact:true}).click()
  await page.evaluate(()=>{for(const [k,v] of Object.entries(window.__fixture.themes.dark))document.documentElement.style.setProperty(k,v);window.codexProxyPlugin.theme='dark';window.dispatchEvent(new Event('codex-proxy-themechange'))})
  assert.equal(await page.locator('meta[name="codex-proxy-ui-theme-prefix"]').getAttribute('content'),'z')
  assert.equal(await page.locator('html').getAttribute('data-theme'),'dark')
  assert.equal(await page.locator('p').first().evaluate(el=>getComputedStyle(el).color),
    await page.evaluate(()=>{const el=document.createElement('span');el.style.color='var(--z-color-text-secondary)';document.body.append(el);const color=getComputedStyle(el).color;el.remove();return color}))
  await page.getByRole('button',{name:'保存全部参数',exact:true}).waitFor()
  await page.setViewportSize({width:375,height:812})
  for(const key of Object.keys(sections)) {
    await selectSection(key)
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'settings overflow on phones')
  }
  await selectSection('request')
  await page.setViewportSize({width:430,height:932})
  await page.screenshot({path:resolve(shots,'mobile.png'),fullPage:true})
  await page.getByRole('button',{name:'账户检测',exact:true}).click()
  await assertSelectionVisible()
  await page.getByLabel('订阅类型筛选',{exact:true}).click()
  await page.getByRole('option',{name:'全部订阅',exact:true}).click()
  await page.getByRole('listbox').waitFor({state:'hidden'})
  await checkPlanColors()
  await page.getByLabel('账户排序',{exact:true}).click()
  await page.getByRole('option',{name:'订阅升序',exact:true}).click()
  assert.equal(await planBadges.first().innerText(),'team')
  await page.getByLabel('账户排序',{exact:true}).click()
  await page.getByRole('option',{name:'默认排序',exact:true}).click()
  const checkMobileWidth = async () => {
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth))
    assert.ok(await page.locator('tbody .row-actions button').evaluateAll(buttons=>buttons.length>0 && buttons.every(b=>b.getBoundingClientRect().right<=innerWidth && b.getBoundingClientRect().left>=0)))
  }
  await checkMobileWidth()
  await page.setViewportSize({width:375,height:812})
  await checkMobileWidth()
  await page.setViewportSize({width:430,height:932})
  await page.screenshot({path:resolve(shots,'mobile-accounts.png'),fullPage:true})
  await page.getByRole('button',{name:'检测历史',exact:true}).click()
  await page.getByRole('button',{name:'报告',exact:true}).first().click()
  await page.getByRole('dialog',{name:'检测报告',exact:true}).waitFor()
  await checkMobileWidth()
  await page.screenshot({path:resolve(shots,'mobile-report.png'),animations:'disabled'})
  await page.keyboard.press('Escape')
  await page.getByRole('dialog',{name:'检测报告',exact:true}).waitFor({state:'hidden'})
  await page.getByRole('button',{name:'账户检测',exact:true}).click()
  // A live task must update the list and an already open report without clicks.
  await page.setViewportSize({width:1440,height:1050})
  const nextRunText = async () => (await page.locator('.next-run').innerText()).replace(/\s+/g,' ')
  await page.locator('.schedule-tile').waitFor()
  assert.match((await page.locator('.schedule-tile').innerText()).replace(/\s+/g,' '),/定时检测 已开启 每 30 分钟/)
  assert.match(await nextRunText(),/下次检测 .+/)
  assert.doesNotMatch(await nextRunText(),/（自动）|（手动）/)
  assert.match(await page.locator('.next-run').getAttribute('title'),/下次自动检测/)
  // Starting manual work must leave the enabled automatic schedule unchanged.
  const plannedNextRun=await nextRunText()
  const accountTableTop=()=>page.locator('.account-table').evaluate(el=>{
    let top=0
    for(let node=el;node;node=node.offsetParent) top+=node.offsetTop
    return top
  })
  const tableTopBeforeQueue=await accountTableTop()
  await page.evaluate(()=>{
    const f=window.__fixture,j=f.bootstrap.jobs[0]
    j.status='running';j.nextAt=Date.now()
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.getByRole('button',{name:'停止手动队列',exact:true}).waitFor({timeout:2500})
  assert.equal(await accountTableTop(),tableTopBeforeQueue)
  assert(await page.locator('.queue-bar').evaluate(bar=>{
    const toolbar=bar.closest('.list-toolbar')
    const filter=toolbar.querySelector('[aria-label="检测结果筛选"]')
    const refresh=[...toolbar.querySelectorAll('button')].find(el=>el.textContent.includes('刷新账户'))
    return (filter.compareDocumentPosition(bar) & Node.DOCUMENT_POSITION_FOLLOWING) && (bar.compareDocumentPosition(refresh) & Node.DOCUMENT_POSITION_FOLLOWING)
  }))
  assert.equal(await nextRunText(),plannedNextRun)
  await page.evaluate(()=>{
    const f=window.__fixture
    f.bootstrap.jobs[0].status='completed'
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.getByRole('button',{name:'停止手动队列',exact:true}).waitFor({state:'hidden',timeout:2500})
  assert.equal(await accountTableTop(),tableTopBeforeQueue)
  // Disabling the schedule must flip the summary to the closed state.
  await page.getByRole('button',{name:'参数配置',exact:true}).click()
  await selectSection('schedule')
  await page.getByRole('button',{name:'编辑',exact:true}).click()
  await page.getByText('开启定时检测',{exact:true}).click()
  await page.getByRole('button',{name:'保存全部参数',exact:true}).click()
  await page.waitForFunction(()=>window.__fixture.bootstrap.config.schedules?.[0]?.schedule.enabled===false)
  await page.getByRole('button',{name:'账户检测',exact:true}).click()
  await page.locator('.schedule-tile').filter({hasText:'已关闭'}).waitFor()
  assert.doesNotMatch(await page.locator('.schedule-tile').innerText(),/已开启/)
  assert.match(await nextRunText(),/下次检测 —/)
  await page.getByRole('textbox',{name:'搜索账户',exact:true}).fill('user@example.com')
  await page.evaluate(()=>{
    const f=window.__fixture,j=f.bootstrap.jobs[0]
    j.status=f.report.status='running'
    j.progress=f.report.progress={stage:'receiving',stageStartedAt:Date.now()-2000,updatedAt:Date.now(),detail:{receivedBytes:2048,outputBytes:512,reasoningBytes:1024}}
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.locator('.live-progress').filter({hasText:'正在接收回答'}).waitFor({timeout:2500})
  assert.match(await page.locator('.live-progress').innerText(),/正文 0\.5 KB/)
  assert.doesNotMatch(await page.locator('.live-progress').innerText(),/推理/)
  await page.evaluate(()=>{
    const f=window.__fixture,p=f.bootstrap.jobs[0].progress
    p.updatedAt=Date.now()-10000;f.report.progress.updatedAt=p.updatedAt
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.locator('.live-progress').filter({hasText:'进度已过期'}).waitFor({timeout:2500})
  await page.evaluate(()=>{
    const f=window.__fixture,p=f.bootstrap.jobs[0].progress
    p.updatedAt=Date.now();f.report.progress.updatedAt=p.updatedAt
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.locator('.live-progress').filter({hasText:'正在接收回答'}).waitFor({timeout:2500})
  assert.match(await nextRunText(),/下次检测 —/)
  assert.equal(await page.locator('.detection-source').innerText(),'手动')
  // A newer automatic result must not hide an active manual task from deduplication.
  await page.evaluate(()=>{
    const f=window.__fixture,j=f.bootstrap.jobs[0]
    f.bootstrap.jobs.unshift({...j,id:'auto-ui',source:'schedule',status:'completed',createdAt:Date.now()})
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.locator('.detection-source').filter({hasText:/^定时$/}).waitFor({timeout:2500})
  await page.screenshot({path:resolve(shots,'detection-source.png'),fullPage:true})
  // A long schedule name stays on one line inside its cell, with the full text in the tooltip.
  const setPlan=plan=>page.evaluate(plan=>{const f=window.__fixture;f.bootstrap.jobs.find(j=>j.id==='auto-ui').plan=plan;f.revision++;document.dispatchEvent(new Event('visibilitychange'))},plan)
  await setPlan({id:'long-plan',name:'名称特别长的正常账号夜间定时测试计划'})
  const longSource=page.locator('.detection-source').filter({hasText:'名称特别长'})
  await longSource.waitFor({timeout:2500})
  assert.equal(await longSource.getAttribute('title'),'定时 · 名称特别长的正常账号夜间定时测试计划')
  assert.ok(await longSource.evaluate(el=>el.getBoundingClientRect().height<=20 && el.getBoundingClientRect().right<=el.closest('td').getBoundingClientRect().right))
  await setPlan(null)
  await page.locator('.detection-source').filter({hasText:/^定时$/}).waitFor({timeout:2500})
  assert.equal(await page.getByRole('button',{name:'检测',exact:true}).isDisabled(),true)
  await page.getByRole('button',{name:'停止手动队列',exact:true}).click()
  assert.deepEqual(await page.evaluate(()=>JSON.parse(window.__calls.filter(c=>c.path==='api/cancel').at(-1).body)),{source:'manual'})
  await page.evaluate(()=>{
    const f=window.__fixture
    f.bootstrap.jobs.find(j=>j.source==='manual').status='completed'
    f.bootstrap.jobs.find(j=>j.source==='schedule').status='running'
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.getByRole('button',{name:'停止自动队列',exact:true}).waitFor()
  assert.equal(await page.getByRole('button',{name:'检测',exact:true}).isDisabled(),true)
  await page.getByRole('button',{name:'停止自动队列',exact:true}).click()
  assert.deepEqual(await page.evaluate(()=>JSON.parse(window.__calls.filter(c=>c.path==='api/cancel').at(-1).body)),{source:'schedule'})
  assert.equal(await page.getByRole('button',{name:'停止日志触发队列',exact:true}).count(),0)
  await page.evaluate(()=>{
    const f=window.__fixture
    f.bootstrap.jobs.unshift({...f.bootstrap.jobs[0],id:'passive-ui',source:'passive',status:'queued',createdAt:Date.now()})
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.locator('.detection-source').filter({hasText:/^被动触发$/}).waitFor({timeout:2500})
  await page.getByRole('button',{name:'停止被动触发队列',exact:true}).click()
  assert.deepEqual(await page.evaluate(()=>JSON.parse(window.__calls.filter(c=>c.path==='api/cancel').at(-1).body)),{source:'passive'})
  await page.evaluate(()=>window.__fixture.bootstrap.jobs.shift())
  await page.evaluate(()=>{
    const f=window.__fixture,j={...f.bootstrap.jobs.find(j=>j.source==='manual')}
    delete j.progress
    f.bootstrap.jobs.unshift({...j,id:'trigger-ui',source:'error_code',triggerCode:503,status:'queued',verdict:'',prediction:null,probability:null,message:'请求日志出现 503，已自动排队检测',createdAt:Date.now(),finishedAt:null})
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.locator('.detection-source').filter({hasText:/^日志触发 503$/}).waitFor({timeout:2500})
  await page.locator('.live-progress').filter({hasText:'请求日志出现 503，已自动排队检测'}).waitFor()
  assert.match((await page.locator('.queue-bar').innerText()).replace(/\s+/g,' '),/日志触发 1/)
  await page.getByRole('button',{name:'停止日志触发队列',exact:true}).click()
  assert.deepEqual(await page.evaluate(()=>JSON.parse(window.__calls.filter(c=>c.path==='api/cancel').at(-1).body)),{source:'error_code'})
  await page.getByRole('button',{name:'检测历史',exact:true}).click()
  await page.locator('.detection-source').filter({hasText:/^日志触发 503$/}).waitFor()
  await page.locator('.detection-source').filter({hasText:/^定时$/}).waitFor()
  await page.locator('.detection-source').filter({hasText:/^手动$/}).waitFor()
  await page.screenshot({path:resolve(shots,'history.png'),fullPage:true})
  await page.getByRole('button',{name:'账户检测',exact:true}).click()
  // Restore the original live fixture for the report and retry regression checks.
  await page.evaluate(()=>{
    const f=window.__fixture
    f.bootstrap.jobs=f.bootstrap.jobs.filter(j=>!['auto-ui','trigger-ui'].includes(j.id))
    f.bootstrap.jobs[0].status='running'
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.locator('.detection-source').filter({hasText:/^手动$/}).waitFor({timeout:2500})
  await page.getByRole('button',{name:'报告',exact:true}).click()
  await page.getByText('配置快照与版本',{exact:true}).waitFor()
  const reportsBeforeRetry=await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/report').length)
  await page.evaluate(()=>{
    const f=window.__fixture,j=f.bootstrap.jobs[0]
    f.report.attempts.push({requestId:'retry-request',at:Date.now(),error:'宿主调用预算超时',diagnostics:{kind:'host_budget_timeout',elapsedMs:28000,budgetMs:27900,receivedBytes:2048,outputBytes:512,reasoningBytes:1024}})
    j.attemptCount=f.report.attempts.length;j.roundAttempts=f.report.roundAttempts=1
    j.message=f.report.message='宿主调用预算超时；等待重试'
    j.progress=f.report.progress={stage:'waiting_retry',stageStartedAt:Date.now(),updatedAt:Date.now(),detail:{nextAt:Date.now()+10000}}
    f.revision++
  })
  await page.getByRole('status').filter({hasText:'宿主调用预算超时；等待重试'}).last().waitFor({timeout:2500})
  assert(await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/report').length)>reportsBeforeRetry)
  assert.match(await page.getByRole('status').filter({hasText:'宿主调用预算超时；等待重试'}).last().innerText(),/本轮已尝试 1\/5 次/)
  // A due timer changes no job revision. Polling must still dispatch once
  // and keep refreshing while that POST is waiting for a model.
  const dispatchCount=await page.evaluate(()=>{
    window.__fixture.dispatchReady=true
    document.dispatchEvent(new Event('visibilitychange'))
    return window.__calls.filter(c=>c.path==='api/dispatch').length
  })
  await page.waitForFunction(()=>!!window.finishDispatch,undefined,{timeout:2500})
  const pendingPoll=await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/progress').length)
  await page.waitForFunction(n=>window.__calls.filter(c=>c.path==='api/progress').length>n,pendingPoll,{timeout:2500})
  assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/dispatch').length),dispatchCount+1)
  await page.evaluate(()=>{window.__fixture.dispatchReady=false;window.finishDispatch()})
  await page.getByText(`请求记录（${fixture.report.attempts.length+1}）`,{exact:true}).click()
  await page.getByText('耗时 28.0 秒 · 正文 0.5 KB · 流数据 2.0 KB',{exact:false}).waitFor()
  await page.evaluate(()=>{
    const f=window.__fixture
    f.bootstrap.jobs[0].progress=f.report.progress={stage:'scoring',stageStartedAt:Date.now(),updatedAt:Date.now(),detail:{}}
    f.revision++
  })
  await page.getByRole('status').filter({hasText:'正在分析结果'}).last().waitFor({timeout:2500})
  const beforeReportCalls=await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/report').length)
  await page.evaluate(()=>{
    const f=window.__fixture,j=f.bootstrap.jobs[0]
    f.report.rounds.push({...f.report.rounds[0],number:2})
    f.report.attempts.push({requestId:'partial-request',at:Date.now(),error:null,diagnostics:{kind:'request_timeout',elapsedMs:1000,budgetMs:1000,receivedBytes:2048,outputBytes:512,reasoningBytes:1024,partial:true}})
    j.attemptCount=f.report.attempts.length
    j.roundCount=2;j.status=f.report.status='completed';j.message=f.report.message='本轮检测已自动完成'
    delete j.progress;delete f.report.progress;f.revision++
  })
  await page.getByRole('status').filter({hasText:'本轮检测已自动完成'}).last().waitFor({timeout:2500})
  await page.getByText('已接纳部分结果（样本校验通过）',{exact:true}).waitFor()
  assert(await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/report').length)>beforeReportCalls)
  assert.match(await page.getByLabel('报告轮次',{exact:true}).innerText(),/第2轮/)
  await page.evaluate(()=>{
    const f=window.__fixture,j=f.bootstrap.jobs[0]
    j.groupState=f.report.groupState='pending';j.disableState=f.report.disableState='disabled'
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.waitForTimeout(200)
  await page.evaluate(()=>{
    const f=window.__fixture,j=f.bootstrap.jobs[0]
    j.groupState=f.report.groupState='failed';f.report.groupError='模拟移组失败'
    f.report.message=j.message='已确认降智；已关闭账户调度；移组失败';f.revision++
  })
  await page.getByRole('button',{name:'重试移入分组',exact:true}).waitFor({timeout:2500})
  await page.screenshot({path:resolve(shots,'report-actions.png'),animations:'disabled'})
  const probes=await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/submit').length)
  await page.getByRole('button',{name:'重试移入分组',exact:true}).click()
  await page.getByRole('status').filter({hasText:'已移入指定分组'}).last().waitFor()
  assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/submit').length),probes)
  await page.getByRole('dialog',{name:'检测报告',exact:true}).getByRole('button',{name:'关闭',exact:true}).click()
  await page.getByRole('dialog',{name:'检测报告',exact:true}).waitFor({state:'hidden'})
  // History supports the same select-all pattern and deletes a batch in one request.
  await page.evaluate(()=>{
    const f=window.__fixture,base={...f.bootstrap.jobs[0]}
    delete base.progress
    f.bootstrap.jobs.push(
      {...base,id:'history-two',source:'schedule',status:'completed',createdAt:Date.now()-1000,finishedAt:Date.now()-500,groupState:'none',disableState:'none'},
      {...base,id:'history-three',source:'manual',status:'completed',createdAt:Date.now()-2000,finishedAt:Date.now()-1500,groupState:'none',disableState:'none'},
      {...base,id:'history-running',source:'manual',status:'running',verdict:'',createdAt:Date.now(),finishedAt:null,groupState:'none',disableState:'none'},
    )
    f.revision++;document.dispatchEvent(new Event('visibilitychange'))
  })
  await page.getByRole('button',{name:'检测历史',exact:true}).click()
  await page.getByText('已选 0 条 · 匹配 4 条',{exact:false}).waitFor()
  assert.equal(await page.locator('tbody input[type=checkbox]:disabled').count(),1)
  await page.getByLabel('全选筛选结果（3）',{exact:true}).locator('..').click()
  await page.screenshot({path:resolve(shots,'history.png'),fullPage:true})
  await page.getByRole('button',{name:'删除所选（3）',exact:true}).click()
  await page.getByRole('dialog',{name:'删除检测历史',exact:true}).waitFor()
  await page.screenshot({path:resolve(shots,'delete.png'),animations:'disabled'})
  await page.getByRole('button',{name:'删除 3 条',exact:true}).click()
  await page.getByText('已删除 3 条检测记录。',{exact:true}).waitFor()
  assert.equal(await page.evaluate(()=>window.__fixture.bootstrap.jobs.length),1)
  assert.equal(await page.evaluate(()=>JSON.parse(window.__calls.filter(c=>c.path==='api/delete').at(-1).body).ids.length),3)
  await page.getByText('已选 0 条 · 匹配 1 条',{exact:false}).waitFor()
  await page.evaluate(()=>{Object.defineProperty(document,'hidden',{configurable:true,value:true});document.dispatchEvent(new Event('visibilitychange'))})
  const paused=await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/progress').length)
  await page.waitForTimeout(1200)
  assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.path==='api/progress').length),paused)
  await page.evaluate(()=>{Object.defineProperty(document,'hidden',{configurable:true,value:false});document.dispatchEvent(new Event('visibilitychange'))})
  await page.waitForFunction(count=>window.__calls.filter(c=>c.path==='api/progress').length>count,paused,{timeout:1500})
  const paths=await page.evaluate(()=>window.__calls.map(c=>c.path))
  // Batch moves use the selection across pages, including disabled accounts.
  await page.goto('http://plugin.test/?batch')
  const batchButton=name=>page.getByRole('button',{name,exact:true})
  const batchDialog=page.getByRole('dialog',{name:'确认批量移组'})
  const selectAccount=i=>page.getByLabel(`选择 account-${i}@example.com`,{exact:true}).locator('..').click()
  const moveCalls=()=>page.evaluate(()=>window.__calls.filter(c=>c.path.startsWith('api/move-')).map(c=>[c.path,JSON.parse(c.body)]))
  await page.getByLabel('每页条数',{exact:true}).click()
  await page.getByRole('option',{name:'10 条/页',exact:true}).click()
  await selectAccount(0)
  assert.equal(await batchButton('全部移回正常').count(),0)
  await batchButton('下一页').click()
  await selectAccount(12)
  await batchButton('检测所选（1）').waitFor()
  assert.deepEqual((await page.locator('.list-actions button').allTextContents()).slice(0,3).map(s=>s.trim()),['全部移回正常','全部移入降智','刷新账户'])
  await page.screenshot({path:resolve(shots,'batch-move.png'),animations:'disabled'})
  await batchButton('全部移回正常').click()
  await batchDialog.getByText('测试组',{exact:true}).waitFor()
  assert.match(await batchDialog.innerText(),/account-0@example.com/)
  await batchDialog.getByRole('button',{name:'取消',exact:true}).click()
  assert.deepEqual(await moveCalls(),[])
  await page.setViewportSize({width:375,height:812})
  await checkMobileWidth()
  await batchButton('全部移入降智').click()
  await batchDialog.getByText('降智隔离组',{exact:true}).waitFor()
  await batchButton('确认移组').click()
  await page.getByText('已将 2 个账户移入「降智隔离组」。',{exact:true}).waitFor()
  assert.deepEqual(await moveCalls(),[['api/move-degraded',{accountIds:['acct-0','acct-12'],targetGroupIds:['group-degraded']}]])
  assert.equal(await batchButton('全部移入降智').count(),0)
  await page.setViewportSize({width:1440,height:1050})
  await selectAccount(12)
  await selectAccount(13)
  await batchButton('全部移入降智').click()
  await batchDialog.getByText(/另有 1 个账户/).waitFor()
  await batchDialog.getByRole('button',{name:'取消',exact:true}).click()
  await page.evaluate(()=>{window.__fixture.failMove=true})
  await batchButton('全部移回正常').click()
  await batchButton('确认移组').click()
  await page.getByRole('alert').filter({hasText:'模拟移组失败'}).waitFor()
  await page.evaluate(()=>{window.__fixture.failMove=false})
  await batchButton('全部移回正常').click()
  await batchButton('确认移组').click()
  await page.getByText('已将 2 个账户移入「测试组」。',{exact:true}).waitFor()
  assert.deepEqual((await moveCalls()).at(-1),['api/move-normal',{accountIds:['acct-12','acct-13'],targetGroupIds:['group-test']}])
  assert.equal(await page.evaluate(()=>window.__fixture.accounts[0].enabled),false)
  // The same confirmation works for one account and heterogeneous selections.
  await page.goto('http://plugin.test/?original')
  await batchButton('移回原分组').first().waitFor()
  assert.equal(await batchButton('移回正常').count(),0)
  await batchButton('移回原分组').nth(4).click()
  await page.getByRole('alert').filter({hasText:'无历史原分组信息'}).waitFor()
  assert.deepEqual(await moveCalls(),[])
  await batchButton('关闭错误提示').click()
  await batchButton('移回原分组').first().click()
  const originalDialog=page.getByRole('dialog',{name:'确认移回原分组'})
  await originalDialog.getByText('测试组、正常组',{exact:true}).waitFor()
  await originalDialog.getByRole('button',{name:'确认移组'}).click()
  await page.getByText(/已将 1 个账户移回/).waitFor()
  await selectAccount(2)
  await selectAccount(3)
  await selectAccount(4)
  await page.setViewportSize({width:320,height:812})
  await checkMobileWidth()
  await batchButton('全部移回原分组').click()
  await batchDialog.getByText('未分组',{exact:true}).waitFor()
  await batchDialog.getByText('测试组、正常组',{exact:true}).waitFor()
  await batchDialog.getByText(/另有 1 个账户无历史原分组信息/).waitFor()
  await batchButton('确认移组').click()
  await page.getByText(/已将 2 个账户移回各自的原分组，跳过 1 个/).waitFor()
  assert.deepEqual(await moveCalls(),[
    ['api/move-original',{accountIds:['acct-0'],targetGroupIds:['group-test','group-normal']}],
    ['api/move-original',{accountIds:['acct-2'],targetGroupIds:[]}],
    ['api/move-original',{accountIds:['acct-3'],targetGroupIds:['group-test','group-normal']}],
  ])
  await page.getByRole('alert').filter({hasText:'无历史原分组信息'}).waitFor()
  await page.setViewportSize({width:1440,height:1050})
  // Reproduce RS isolation: opaque origin, scripts allowed, downloads forbidden.
  await page.goto('http://plugin.test/host.html')
  const frame=page.frameLocator('iframe')
  await frame.getByRole('button',{name:'参数配置',exact:true}).click()
  await frame.getByRole('button',{name:'配置备份',exact:true}).click()
  await frame.getByRole('button',{name:'导出配置',exact:true}).click()
  const exported=frame.getByRole('textbox',{name:'导出的配置JSON',exact:true})
  const json=JSON.parse(await exported.inputValue())
  assert.equal(json.format,'modeltrace-health-config');assert.equal(json.config.lowConfidencePercent,20)
  await frame.getByRole('button',{name:'复制配置 JSON',exact:true}).click()
  await frame.getByRole('status').filter({hasText:'modeltrace-health-config.json'}).waitFor()
  await frame.getByLabel('配置文件',{exact:true}).setInputFiles({name:'backup.json',mimeType:'application/json',buffer:Buffer.from(JSON.stringify(json))})
  await frame.getByText('配置已载入表单，请核对计量 Key、目标分组和定时范围，再保存。',{exact:true}).waitFor()
  // CPR stretches the iframe to its content and scrolls outside it: dialogs must open on screen.
  for(const viewport of [{width:1440,height:900},{width:390,height:780}]) {
    await page.setViewportSize(viewport)
    await page.goto('http://plugin.test/tall-host.html')
    const tall=page.frameLocator('iframe'),host=page.locator('main'),scrollTop=()=>host.evaluate(n=>n.scrollTop)
    const dialog=tall.getByRole('dialog',{name:'开始账户检测',exact:true})
    const assertCentred=async(target=dialog)=>{
      await page.waitForTimeout(700)
      const box=await target.boundingBox(),middle=80+(viewport.height-80)/2
      assert(box.y>=80&&box.y+box.height<=viewport.height,`dialog off screen: ${JSON.stringify(box)}`)
      assert(Math.abs(box.y+box.height/2-middle)<=2,`dialog not centred: ${JSON.stringify(box)}`)
    }
    const detect=tall.getByRole('button',{name:'检测',exact:true}).and(tall.locator(':enabled'))
    await detect.first().waitFor()
    await tall.locator('body').evaluate(()=>{Object.assign(window.__fixture.bootstrap.errorTrigger,{enabled:true,passive:true,matchedAt:Date.now(),matchedAccount:'test@example.com',matchedCode:'WebSocket · top_p 命中'});document.dispatchEvent(new Event('visibilitychange'))})
    // Playwright's locator.click retries can scroll the host before pointerdown.
    // Let the page transition settle and send a real click at the visible control.
    const clickVisible=async button=>{
      const box=await button.boundingBox()
      const x=box.x+box.width/2,y=box.y+box.height/2
      assert(x>0&&x<viewport.width&&y>80&&y<viewport.height,JSON.stringify(box))
      await page.mouse.click(x,y)
    }
    const checkDialog=async(button,name)=>{
      await button.scrollIntoViewIfNeeded()
      const before=await scrollTop()
      await clickVisible(button)
      const panel=tall.getByRole('dialog',{name,exact:true})
      await panel.waitFor()
      await assertCentred(panel)
      assert.equal(await scrollTop(),before,name)
      await page.keyboard.press('Escape')
      await panel.waitFor({state:'hidden'})
      assert.equal(await scrollTop(),before,name)
    }
    await tall.locator('.last-hit').waitFor()
    await checkDialog(tall.locator('.last-hit'),'最近命中')
    const control=name=>tall.getByRole('button',{name,exact:true})
    await tall.getByLabel('选择 account-0@example.com',{exact:true}).locator('..').click()
    await tall.getByLabel('选择 account-12@example.com',{exact:true}).locator('..').click()
    await checkDialog(control('全部移入降智'),'确认批量移组')
    await control('检测历史').click()
    await checkDialog(control('报告').first(),'检测报告')
    await tall.getByLabel(/^全选筛选结果/).locator('..').click()
    await checkDialog(tall.getByRole('button',{name:/^删除所选/}),'删除检测历史')
    await control('参数配置').click()
    await control('被动检测').click()
    await checkDialog(control('使用说明'),'被动检测使用说明')
    await control('账户检测').click()
    for(const button of [detect.first(),detect.last()]) {
      await button.scrollIntoViewIfNeeded()
      const before=await scrollTop()
      await clickVisible(button)
      await dialog.waitFor()
      await assertCentred()
      assert.equal(await scrollTop(),before)
      await host.evaluate(n=>{n.scrollTop+=400})
      await assertCentred()
      const onClose=await scrollTop()
      await dialog.getByRole('button',{name:'取消',exact:true}).click()
      await dialog.waitFor({state:'hidden'})
      await page.waitForTimeout(200)
      assert.equal(await scrollTop(),onClose,'return focus must not scroll the host')
    }
    // Muting the dialog points to the setting, submits directly, and can be undone in settings.
    await detect.last().scrollIntoViewIfNeeded()
    await detect.last().click()
    await dialog.getByRole('button',{name:'不再弹出',exact:true}).click()
    await dialog.getByText(/参数配置 → 触发方式 → 手动触发/).waitFor()
    await assertCentred()
    const buttons=await Promise.all(['不再弹出','恢复弹出','取消'].map(name=>dialog.getByRole('button',{name,exact:true}).boundingBox({timeout:500}).catch(()=>null)))
    assert(buttons[0]===null&&buttons[1].x<buttons[2].x)
    await page.screenshot({path:resolve(shots,`confirm-muted-${viewport.width}.png`)})
    await dialog.getByRole('button',{name:'取消',exact:true}).click()
    await dialog.waitFor({state:'hidden'})
    await detect.last().click()
    const toast=tall.getByRole('status').filter({hasText:'检测任务已保存'})
    await toast.waitFor()
    await page.waitForTimeout(500)
    assert.equal(await dialog.count(),0)
    const toastBox=await toast.boundingBox()
    assert(toastBox.y>=80&&toastBox.y<=160,`toast not at top: ${JSON.stringify(toastBox)}`)
    assert(Math.abs(toastBox.x+toastBox.width/2-viewport.width/2)<=2,`toast not centred: ${JSON.stringify(toastBox)}`)
    await toast.waitFor({state:'hidden',timeout:2100})
    await host.evaluate(n=>{n.scrollTop=0})
    await tall.getByRole('button',{name:'参数配置',exact:true}).click()
    await tall.getByRole('button',{name:'手动触发',exact:true}).click()
    const confirmSwitch=tall.getByRole('switch',{name:'手动检测前弹出确认窗口'})
    assert.equal(await confirmSwitch.isChecked(),false)
    await confirmSwitch.locator('..').click()
    await page.screenshot({path:resolve(shots,`confirm-setting-${viewport.width}.png`)})
    await tall.getByRole('button',{name:'保存全部参数',exact:true}).click()
    await tall.getByText('参数已保存。',{exact:true}).waitFor()
    await tall.getByRole('button',{name:'账户检测',exact:true}).click()
    await detect.first().click()
    await dialog.waitFor()
  }
  await assertNoUsage()
  assert.deepEqual(errors,[])
  for(const path of ['api/submit','api/models','api/config','api/banks/check','api/banks/apply','api/banks/rollback','api/report','api/config/preview','api/retry-group'])assert(paths.includes(path),path)
  console.log(JSON.stringify({ui:'passed',checks:['request observations, filtering, signal details, reset and reduced motion','last hit and focus restoration in a scrolled iframe','passive guide matrix, mobile layout and keyboard dismissal','settings section navigation and mobile table reflow','immediate dispatch and single-flight retry on unchanged progress','three result categories in accounts and history','latest result and unfinished stale verdict classification','combined result/search/subscription/status/group filters','result filtering resets pagination and preserves selection','queue shortcuts, clear filters and live category updates','history category search and selection','usage display and polling removed','unclipped checkboxes on desktop and mobile','colored account statuses','automatic next run independent from manual tasks','manual work preserves enabled automatic schedule','source labels after detection time in accounts and history','manual submit blocked during automatic detection','source-scoped queue cancellation','log-triggered queue cancellation and source label','request-log trigger status tile','verdict shown once with compact time','report trigger source, degraded highlight and model expander','history select all and batch delete','active manual task remains locked behind newer automatic result','single save button','search','subscription filter','batch submit','independent request-log and schedule subscription and group multi-selects','legacy group import and clearing','configuration save','defaults and independent action options','JSON backup and import preview','backup and import inside RS sandbox','dialogs centred on screen in a full-height host iframe','muted detection confirmation and its setting','group action refresh and retry without probing','model catalog','bank update and rollback','report','mobile and dark mode','live progress within 2.5 seconds','stale receiving progress expires','retry reason and diagnostics refresh without clicks','automatic report completion','pause and resume on visibility change'],pageErrors:errors},null,2))
} finally {await browser.close()}
