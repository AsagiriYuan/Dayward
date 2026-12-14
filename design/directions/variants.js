// Shared membership model, editor, ledger, and settings come from the journal prototype.
const variant=html.dataset.design
const tabsForBoard=()=>'<div class="tabs">'+['全部','即将到期','已到期'].map((x,i)=>'<button data-filter="'+i+'" aria-pressed="'+(filter===i)+'">'+x+'<span>'+filtered(i).length+'</span></button>').join('')+'</div>'
const filtered=(i=filter)=>current().filter(m=>!i||(i===1?soon(m):m.end<now))
const addButton='<button class="primary" data-do="add" id="add">'+icon('plus')+'添加会员</button>'
const shortDate=m=>Number(m.end.slice(5,7))+' 月 '+Number(m.end.slice(8))+' 日'
const status=m=>m.end<now?'已到期':m.end===now?'今天到期':m.start>now?'尚未开通':soon(m)?'即将到期':'有效期内'
const pct=m=>m.start&&m.start<=now&&m.end>=now&&m.start<m.end?Math.round(days(m.end)/days(m.end,m.start)*100):null
const symbol=c=>'<svg viewBox="0 0 24 24" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor" fill="none" aria-hidden="true">'+c+'</svg>'
const pen=symbol('<path d="m4 16 12-12q2-2 4 0t0 4L8 20l-5 1zM14 6l4 4"/>')
const navBrand='<button class="mark" data-page="0"><img alt="" src="@@APP@@">循日 <span>Dayward</span></button>'
const navActions=()=>'<div class="tools"><button data-page="2" title="桌面组件" aria-label="桌面组件">'+icon('screen')+'</button><button data-page="3" title="设置" aria-label="设置">'+icon('settings')+'</button></div>'
const expenseLink=()=>'<button class="money" data-page="1">'+icon('wallet')+'<span>累计消费</span><b>¥ '+money(amount())+'</b>'+icon('right')+'</button>'
const noItems=()=>empty(data.items.length?'没有符合条件的会员':'添加第一项会员，记下到期日')
let activeMember, monthOpen=false
function countLabel(m){
 if(m.end<=now||m.start>now)return '<span class="state">'+status(m)+'</span>'
 const n=days(m.end)
 return '<span class="digits" style="--digits:'+String(n).length+'">'+n+'</span><span class="unit">天</span>'
}
function focusContent(m) {
 if(!m)return '<div class="coast-name">循日</div>'
 const n=pct(m)
 return '<div class="coast-name">'+escapeText(m.name)+'</div><div class="coast-number">'+countLabel(m)+'</div>'+
  '<div class="coast-date">'+printDate(m.end)+' 到期</div>'+
  (n===null?'':'<div class="coast-meter">'+meter(n)+'</div>')+
  '<div class="coast-cta"><button data-renew="'+m.id+'">快捷续费 '+icon('arrow')+'</button><button data-edit="'+m.id+'" title="编辑会员" aria-label="编辑会员">'+pen+'</button></div>'
}
function coastBoard(){
 const rows=filtered(),m=rows.find(x=>x.id===activeMember)||rows[0]
 activeMember=m?.id
 page.innerHTML='<div id="coast"><section class="sea">'+navBrand+'<div class="focus">'+focusContent(m)+'</div></section>'+
 '<section class="subscriptions"><div class="between"><h1>我的会员</h1>'+navActions()+'</div><div class="headrow">'+tabsForBoard()+addButton+'</div>'+
 '<div class="entries" id="list">'+(rows.map(x=>'<div class="entry '+(soon(x)?'due':'')+'" data-current="'+(m===x)+'"><button class="focus-row" data-select="'+x.id+'" aria-pressed="'+(m===x)+'">'+service(x,shortDate(x)+(soon(x)?' · 临期':' 到期'))+remain(x)+'</button><button class="edit-row" aria-label="编辑'+escapeText(x.name)+'" data-edit="'+x.id+'">'+pen+'</button></div>').join('')||noItems())+'</div><div class="coast-foot">'+expenseLink()+'</div></section></div>'
}
function switchFocus(id){
 const m=data.items.find(m=>m.id===id)
 if(!m||id===activeMember)return
 const reverse=days(m.end)<days(data.items.find(x=>x.id===activeMember)?.end)
 activeMember=id
 for(const el of page.querySelectorAll('[data-select]')){
  const selected=+el.dataset.select===id
  el.closest('.entry').dataset.current=selected
  el.setAttribute('aria-pressed',String(selected))
 }
 $('.focus').innerHTML=focusContent(m)
 animate($('.coast-number'),[{transform:'translateY('+(reverse?'-':'')+'16px)',opacity:0},{transform:'none',opacity:1}],270)
 animate($('.coast-name'),[{opacity:0},{opacity:1}],190)
}
function dial(m){
 if(m.end<now)return '<div class="dial"><div class="readout"><span class="state">已过</span><b>'+Math.abs(days(m.end))+'</b><span class="state">天</span></div></div>'
 const percent=pct(m)
 const ticks=Array.from({length:51},(_,i)=>{
    const active=percent!==null&&i<Math.round(percent*51/100)
    return '<path style="--delay:'+i*7+'ms" class="'+(active?'lit':'unlit')+'" transform="rotate('+(-133+i*5.32)+' 90 90)" d="M90 8v'+(i%5===0?14:9)+'"/>'
 }).join('')
 return '<div class="dial">'+(percent===null?'':'<svg aria-hidden="true" viewBox="0 0 180 162">'+ticks+'</svg>')+
 '<div class="readout">'+countLabel(m)+'</div>'+(percent===null?'':'<div class="percent">剩余 '+percent+'%</div>')+'</div>'
}
function sodaBoard(){
 const rows=filtered()
 page.innerHTML='<div class="console"><div class="soda-top">'+navBrand+'<div class="soda-actions">'+navActions()+addButton+'</div></div>'+
 '<div class="subnav">'+tabsForBoard()+expenseLink()+'</div>'+
 '<div id="list" class="dials">'+(rows.map((m,i)=>'<button class="cell '+(m.end<now?'past':i===0?'lemon':'')+'" data-edit="'+m.id+'"><div class="cell-head">'+service(m)+'<span class="kebab">'+icon('right')+'</span></div>'+dial(m)+'<div class="cell-foot"><span>'+printDate(m.end)+'</span><span class="condition">'+status(m)+'</span></div></button>').join('')||noItems())+'</div></div>'
}
function cosmos(){
 return '<svg class="cosmos" viewBox="0 0 200 80" aria-hidden="true"><g fill="none" stroke="currentColor" stroke-width="1"><ellipse cx="102" cy="42" rx="78" ry="20" transform="rotate(-18 102 42)" opacity=".52"/><ellipse cx="102" cy="42" rx="93" ry="26" transform="rotate(-8 102 42)" stroke-dasharray="2 5" opacity=".48"/><circle cx="103" cy="40" r="30" fill="var(--moon)" stroke="none"/><path d="M74 33q38 2 46-16-5-5-15-7A30 30 0 0 0 74 33" fill="var(--moonshade)" stroke="none"/><path d="M75 51q30-3 57-18" stroke="var(--paper)" stroke-width="3"/><path d="M72 52q39-4 64-19"/><circle cx="48" cy="67" r="4" fill="var(--pine)"/><circle cx="153" cy="11" r="4" fill="var(--moonshade)" stroke="none"/></g><path fill="currentColor" d="M48 12Q49 21 56 22 49 23 48 31 47 23 40 22 47 21 48 12M161 46Q162 53 168 54 162 55 161 62 160 55 154 54 160 53 161 46"/></svg>'
}
function monthGrid(){
 const [y,m]=month.split('-').map(Number),first=(new Date(y,m-1,1).getDay()+6)%7,sz=new Date(y,m,0).getDate()
 const weeks=Math.ceil((first+sz)/7)
 const daysHTML=Array.from({length:weeks*7},(_,i)=>{
 const dt=new Date(y,m-1,i-first+1),s=iso(dt),out=dt.getMonth()!==m-1
 const list=current().filter(r=>r.end===s),hit=list[0]
 const cls='daybox '+(out?'faint ':'')+(hit?'event ':'')+(s===now?'now ':'')+(picked===s?'selected ':'')+(hit&&soon(hit)?'close':'')
 const desc=printDate(s)+(hit?'，'+list.map(x=>x.name).join('、')+'到期':'')
 const mark=hit?badge(hit.k)+(list.length>1?'<small>+'+(list.length-1)+'</small>':''):''
 return '<button class="'+cls+'" data-pick="'+s+'" aria-label="'+escapeText(desc)+'" title="'+escapeText(desc)+'" aria-pressed="'+(picked===s)+'"><span class="num">'+dt.getDate()+'</span>'+mark+'</button>'
 }).join('')
 return '<div class="orbit"><div class="orbit-head"><h1><b>'+m+'</b> 月 <span>'+y+'</span></h1>'+cosmos()+'<div class="arrows"><button data-step="-1" aria-label="上月">'+icon('left')+'</button><button data-step="0">今天</button><button data-step="1" aria-label="下月">'+icon('right')+'</button></div></div><div class="dates" style="--weeks:'+weeks+'">'+[...'一二三四五六日'].map(k=>'<span>周'+k+'</span>').join('')+daysHTML+'</div><div class="orbit-foot"><span><i></i>今天</span><span><i></i>到期日</span>'+expenseLink()+'</div></div>'
}
function orbitBoard(){
 const monthOnly=month!==now.slice(0,7)
 const rows=current().filter(x=>picked?x.end===picked:monthOnly?x.end.startsWith(month):x.end>=now)
 if(monthOnly||picked)rows.sort((a,b)=>a.end.localeCompare(b.end))
 const heading=picked?printDate(picked):monthOnly?Number(month.slice(-2))+' 月到期':'接下来'
 const noResults=picked?'<div class="empty">当天没有会员到期<button class="plain" data-do="add">在这天添加会员</button></div>':empty(monthOnly?'这个月没有会员到期':'没有待到期的会员')
 const action=picked?'<button class="clear-day" data-pick="'+picked+'" aria-label="取消选中日期">'+icon('x')+'</button>':'<span>'+rows.length+' 项</span>'
 let lastMonth=''
 const side=rows.map(x=>{
 let group=x.end.slice(0,7)
 const prefix=lastMonth!==group&&!picked&&!monthOnly?'<div class="month-label">'+(group.slice(0,4)===now.slice(0,4)?'':group.slice(0,4)+' 年 ')+Number(group.slice(-2))+' 月</div>':''
 lastMonth=group
 return prefix+'<button data-edit="'+x.id+'" class="plan '+(soon(x)?'near':'')+'"><span class="plan-top">'+service(x,shortDate(x)+' 到期')+remain(x)+'</span>'+progress(x)+'</button>'
 }).join('')
 page.innerHTML='<div class="orbits '+(monthOpen?'expanded':'')+'"><div class="orbit-top">'+navBrand+'<button data-toggle-cal class="cal-trigger">'+(monthOpen?'收起月历':'展开月历')+'</button>'+navActions()+addButton+'</div>'+monthGrid()+
 '<section class="agenda"><div class="between"><h2>'+heading+'</h2>'+action+'</div><div class="agenda-list" id="list">'+(side||noResults)+'</div></section></div>'
}
if(variant!=='a'){
 const originalDraw=draw
 const oldNav=navigation
 navigation=()=>{
   oldNav()
   if(section) $('#nav').innerHTML=navBrand+$('#nav').innerHTML
 }
 board=({b:coastBoard,c:sodaBoard,d:orbitBoard})[variant]
 draw=(move=false)=>{html.classList.toggle('home',section===0);originalDraw(move)}
 document.addEventListener('click',e=>{
   const b=e.target.closest('button')
   if(!b||b.closest('dialog'))return
   const d=b.dataset
   if(d.select)switchFocus(+d.select)
   if(d.renew)edit(+d.renew,true)
   if(d.pick){
     picked=d.pick===picked?'':d.pick
     if(picked)month=picked.slice(0,7)
     monthOpen=false;board();page.querySelector('[data-pick="'+d.pick+'"]')?.focus({preventScroll:true})
     animate($('.agenda-list'),[{opacity:.3,transform:'translateX(5px)'},{opacity:1,transform:'none'}])
   }
   if(d.step!==undefined){
     const [y,m]=month.split('-').map(Number)
     month=+d.step?iso(new Date(y,m-1+(+d.step),1)).slice(0,7):now.slice(0,7)
     picked=''
     board();page.querySelector('[data-step="'+d.step+'"]').focus()
     animate($('.dates'),[{opacity:.35,transform:'translateX('+(+d.step*14)+'px)'},{opacity:1,transform:'none'}])
   }
   if(d.toggleCal!==undefined){monthOpen=!monthOpen;board()}
   if(d.do==='add'&&variant==='d'&&picked){const end=sheet.querySelector('[name=end]');if(end)end.value=picked}
 },false)
}
window.designAPI={
 changeTheme:()=>applyTheme(dark()?'light':'dark'),
 dark,editing:()=>sheet.open,
 currentSection:()=>section,
 updateSection:n=>{section=n;filter=0;picked='';draw()},
}
