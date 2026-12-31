const el=id=>document.getElementById(id);
const defaultStationNames={A:'組裝機 A',B:'檢測機 B',C:'清洗機 C',WIP:'立庫出入庫',CUT:'雷射切割機',CNC:'CNC 加工機',OVEN:'烘烤爐',PACK:'包裝機'};
const stationNames={...defaultStationNames};
let lastSyncedMapKey='';
function syncStationNamesFromEquipment(){
  const eq=equipment();
  if(!eq)return;
  const mapName=eq.active_map_name||'預設模擬地圖';
  const devCount=(eq.devices||[]).length;
  const scopeEl=el('page-scope');
  if(scopeEl){
    scopeEl.textContent=service==='wcs'
      ? `目前地圖：${mapName} · 整張搬運作業與 RCS／ECS 同步追蹤`
      : `目前地圖：${mapName} · ${devCount} 個取放料站 · 信號與交接目前為模擬`;
  }
  const mapKey=String(eq.active_map_id??0)+':'+JSON.stringify(eq.station_labels||{});
  if(mapKey===lastSyncedMapKey)return;
  lastSyncedMapKey=mapKey;
  for(const k of Object.keys(stationNames))delete stationNames[k];
  Object.assign(stationNames,defaultStationNames,eq.station_labels||{});
  deviceKey='';jobKey='';interactionKey='';
}
const steps={WAIT_SOURCE:'來源就緒',RESERVE:'保留用車',TO_SOURCE:'前往取料',PICK:'取料握手',WAIT_DEST:'目的地就緒',TO_DEST:'送往終點',DROP:'放料握手',RELEASE:'解除用車',DONE:'完成'};
const stateNames={RESUMING:'接續核對中',TIMED_OUT:'交接逾時',FAILED:'設備交接異常',RECOVERING:'人工復歸中',CANCELING:'取消中',CANCELED:'已取消',QUEUED:'等待處理',RUNNING:'處理中',WAITING:'等待條件',COMPLETED:'已完成',INTERRUPTED:'待人工確認',REQUESTED:'等待設備允許',ALLOWED:'已允許，交接中',PAUSED:'流程暫停'};
let snapshot=null,activePanel=service==='wcs'?'jobs':'devices',loading=false,actionError='';
const openHistory=new Set(),pendingDevices=new Set();
const uncertainStatuses=['INTERRUPTED','TIMED_OUT','FAILED'];
let jobKey='',deviceKey='',interactionKey='';
el('job-search').value=new URLSearchParams(location.search).get('job')||'';
function txt(tag,text,parent,className){const node=document.createElement(tag);node.textContent=text;if(className)node.className=className;if(parent)parent.append(node);return node;}
function time(ms){return ms==null?'—':new Date(Number(ms)+8*3600000).toISOString().replace('T',' ').replace('Z',' +08:00');}
function pill(parent,status,label){return txt('span',label||stateNames[status]||status,parent,'status-pill '+status);}
function empty(parent,text){txt('div',text,parent,'empty');}
function reviewed(op,eq){return (eq?.reconciliations||[]).some(r=>r.job_id===op.job_id)||(eq?.confirmed_results||[]).some(r=>r.command_id===op.command_id);}
function equipment(){return service==='ecs'?snapshot:snapshot?.equipment;}
function setPanel(panel,updateHash=false){
  if(!['jobs','devices','interactions','attention'].includes(panel)||(service==='ecs'&&['jobs','attention'].includes(panel)))panel=service==='wcs'?'jobs':'devices';
  activePanel=panel;
  document.querySelectorAll('[role=tabpanel]').forEach(node=>{
    const show=node.id==='service-'+panel;
    const wasHidden=node.hidden;
    node.hidden=!show;
    if(show&&wasHidden&&window.UiMotion)window.UiMotion.animateEnter(node,{y:5,duration:0.18});
  });
  document.querySelectorAll('[data-panel]').forEach(node=>{
    const selected=node.dataset.panel===panel;
    node.setAttribute('aria-selected',String(selected));
    node.tabIndex=selected?0:-1;
    const target=el(node.getAttribute('aria-controls'));
    if (target) target.setAttribute('aria-labelledby',node.id);
  });
  if(updateHash){history.replaceState(null,'','#'+panel);window.scrollTo({top:0,behavior:'instant'});}
}
window.addEventListener('hashchange',()=>setPanel(location.hash.slice(1)));
el('attention-tab').hidden=service!=='wcs';el('jobs-tab').hidden=service!=='wcs';el('open-ecs').hidden=service==='ecs';if(el('ecs-source-add-btn'))el('ecs-source-add-btn').hidden=service!=='ecs';
const serviceTabs=[...document.querySelectorAll('[data-panel]:not([hidden])')];
serviceTabs.forEach((button,index)=>{
  button.onclick=()=>setPanel(button.dataset.panel,true);
  button.addEventListener('keydown',event=>{
    const offset=event.key==='ArrowRight'?1:event.key==='ArrowLeft'?-1:0;
    if (!offset&&event.key!=='Home'&&event.key!=='End') return;
    event.preventDefault();
    const next=event.key==='Home'?serviceTabs[0]:event.key==='End'?serviceTabs.at(-1)
      :serviceTabs[(index+offset+serviceTabs.length)%serviceTabs.length];
    setPanel(next.dataset.panel,true);
    next.focus();
  });
});
el('service-eyebrow').textContent=service==='wcs'?'WORKFLOW / WCS':'EQUIPMENT / ECS';
el('title').textContent=service==='wcs'?'WCS 作業流程':'ECS 設備管理';
el('intro').textContent=service==='wcs'?'追蹤整張搬運作業，協調車輛移動、設備等待與取放料交接。':'查看機台狀態與設備握手，操作模擬信號以確認流程如何前進。';
el('devices-title').textContent=service==='wcs'?'ECS 設備狀態':'模擬設備信號';
el('devices-intro').textContent=service==='wcs'?'此頁唯讀；設備信號統一由 ECS 頁面操作。':'點選信號切換狀態。故障以紅色標示，正常與允許狀態以綠色標示。';
el('devices-tab').textContent=service==='wcs'?'設備狀態':'設備信號';
el('page-scope').textContent=service==='wcs'?'整張搬運作業與 RCS／ECS 同步追蹤':'讀取啟用地圖機台清單中 · 信號與交接目前為模擬';
document.title=el('title').textContent+'｜AGV 調度工作台';
setPanel(location.hash.slice(1)||activePanel);

async function api(path,body){const response=await fetch(path,body===undefined?{}:{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)});const value=await response.json();if(!response.ok)throw Error(value.error||'請求失敗');return value;}
function renderError(){const error=actionError||snapshot?.storage_error||snapshot?.equipment_error||snapshot?.equipment?.storage_error||'';el('error').hidden=!error;el('error').textContent=error;}
function renderMetrics(){
  const jobs=snapshot.jobs||[],eq=equipment(),operations=eq?.interactions||[];
  const metrics=service==='wcs'?
    [['既有作業進行中',jobs.filter(j=>!['COMPLETED','CANCELED','INTERRUPTED'].includes(j.status)).length,''],['既有作業等待',jobs.filter(j=>j.status==='WAITING'&&!j.paused).length,'warning'],['既有作業完成',jobs.filter(j=>j.status==='COMPLETED').length,'success'],['待處理／核對（全部）',snapshot?.attention?.summary?.total??jobs.filter(j=>j.status==='INTERRUPTED').length,'danger']]:
    [['設備總數',eq?.devices?.length||0,''],['故障設備',(eq?.devices||[]).filter(d=>d.fault).length,'danger'],['交接中',operations.filter(op=>['REQUESTED','ALLOWED'].includes(op.status)).length,'warning'],['交接待確認',operations.filter(op=>uncertainStatuses.includes(op.status)&&!reviewed(op,eq)).length,'danger']];
  const host=el('service-metrics');
  if(host.children.length!==metrics.length){
    host.replaceChildren();
    metrics.forEach(([label,value,tone])=>{
      const card=txt('div','',host,'metric-card');card.dataset.tone=tone;
      txt('span',label,card);
      const numEl=txt('strong','',card);
      if(window.UiMotion)window.UiMotion.setNumber(numEl,value,{decimals:0});else numEl.textContent=String(value);
      if(window.UiMotion)window.UiMotion.animateEnter(card,{y:6,duration:0.22});
    });
  } else {
    metrics.forEach(([label,value,tone],i)=>{
      const card=host.children[i];
      card.dataset.tone=tone;
      const lbl=card.querySelector('span'),numEl=card.querySelector('strong');
      if(lbl&&lbl.textContent!==label)lbl.textContent=label;
      if(numEl){if(window.UiMotion)window.UiMotion.setNumber(numEl,value,{decimals:0});else numEl.textContent=String(value);}
    });
  }
}
function renderJobs(){
  if(!snapshot)return;
  syncStationNamesFromEquipment();
  const query=el('job-search').value.trim().toLowerCase(),filter=el('job-filter').value,dateVal=el('job-date')?.value||'';
  const jobs=(snapshot.jobs||[]).filter(job=>{
    const match=filter==='all'||(filter==='paused'?job.paused:filter==='open'?!['COMPLETED','CANCELED','INTERRUPTED'].includes(job.status):job.status===filter);
    const dateOk=!dateVal||time(job.created_at).slice(0,10)===dateVal;
    return match&&dateOk&&[job.id,job.from,job.to,job.vehicle_id,stationNames[job.from],stationNames[job.to]].join(' ').toLowerCase().includes(query);
  }).reverse();
  el('job-count').textContent='符合 '+jobs.length+' 張作業';
  const key=JSON.stringify(jobs.map(({updated_at,...rest})=>rest));if(jobKey===key)return;jobKey=key;
  const list=el('jobs');list.replaceChildren();if(!jobs.length){empty(list,filter==='all'&&!query?'尚無作業，請從介接服務提出搬運需求。':'沒有符合條件的作業。');return;}
  jobs.forEach(job=>{
    const card=txt('article','',list,'service-job');card.dataset.job=job.id;
    const head=txt('div','',card,'service-job-head'),identity=txt('div','',head);
    const routeEl=txt('div','',identity,'job-route');txt('span','搬運',routeEl,'kind-pill kind-transport');routeEl.append(document.createTextNode((stationNames[job.from]||job.from)+' → '+(stationNames[job.to]||job.to)));
    txt('div',job.id,identity,'mono');const badges=txt('div','',head,'job-badges');pill(badges,job.status);if(job.paused)pill(badges,'PAUSED');
    const body=txt('div','',card,'service-job-body');
    txt('div',job.status==='COMPLETED'?'移動與設備交接均已完成':job.status==='CANCELED'?'取消已確認，未執行後續作業':job.status==='RESUMING'?'核對原車與設備後接續原作業':job.status==='RECOVERING'?'人工確認已保存，核對車況與設備後解除保留':job.status==='CANCELING'?'取消處理中，正在確認停止與資源狀態':job.status==='INTERRUPTED'?'保留用車與進度，等待人工確認':(job.paused?'流程暫停於：':job.status==='WAITING'?'正在等待：':'目前步驟：')+(steps[job.step]||job.step),body,'job-stage-caption');
    const stepList=Object.entries(steps),current=Math.max(0,Object.keys(steps).indexOf(job.step));
    const pct=job.status==='COMPLETED'?100:Math.round(((current+(job.status==='RUNNING'?0.5:0))/Math.max(1,stepList.length-1))*100);
    const track=txt('div','',body,'job-progress-track');
    const fill=txt('div','',track,'job-progress-fill'+(job.status==='COMPLETED'?' done':['CANCELED','INTERRUPTED'].includes(job.status)?' stopped':job.status==='WAITING'?' waiting':''));
    const targetPct=Math.min(100,Math.max(6,pct));
    if(window.UiMotion)window.UiMotion.animateWidth(fill,targetPct);else fill.style.width=targetPct+'%';
    const stages=txt('div','',body,'job-stages');
    stepList.forEach(([step,label],index)=>{
      const isCur=step===job.step;
      const cls='job-stage'+(job.status==='COMPLETED'||index<current?' done':isCur?(['CANCELED','INTERRUPTED'].includes(job.status)?' stopped':job.status==='WAITING'?' waiting':' current'):'');
      const chip=txt('span','',stages,cls);
      txt('i',job.status==='COMPLETED'||index<current?'✓':String(index+1),chip,'job-stage-num');
      chip.append(document.createTextNode(label));
    });
    const context=txt('div','',body,'job-context');txt('span','作業用車：'+(job.vehicle_id||'尚未指派'),context);txt('span',job.status==='INTERRUPTED'?'載貨／交接結果待確認':'WCS 最近載貨紀錄：'+(job.loaded?'模擬已取料':'模擬未載貨'),context);
    if(job.created_by)txt('span','提出人：'+job.created_by,context);
    if(job.canceled_by)txt('span','取消人：'+job.canceled_by,context);
    if(job.wait_reason){
      const isInterlock=/交接條件|互鎖|ECS|故障|有料|可收料|門檻/.test(job.wait_reason)&&job.status==='WAITING';
      const wBox=txt('div','',body,'job-wait'+(job.status==='INTERRUPTED'?' interrupted':isInterlock?' interlock':''));
      txt('span',job.wait_reason,wBox);
      if(isInterlock){const link=txt('a','前往 ECS 檢視訊號 ↗',wBox,'job-ecs-link');link.href='http://127.0.0.1:8216/';link.target='_blank';link.rel='noopener';if(window.UiMotion)window.UiMotion.animateEnter(wBox,{y:4,duration:0.2});}
    }
    if(job.alarm){const a=job.alarm,box=txt('div','',body,'equipment-alarm');txt('strong',(job.recovery?.state==='DONE'?'歷史異常（已人工對帳） · ':'')+a.owner+' · '+a.code+' · '+a.station,box);txt('span',a.message,box);txt('span','發生 '+time(a.occurred_at)+(a.command_id?' ／ '+a.command_id:''),box);txt('span',job.recovery?.state==='DONE'?'處理：人工確認與模擬復歸已完成，保留此異常紀錄。':'處理：確認異常後接續原作業，或取消並人工結案。',box);}
    if(job.wait_deadline_at)txt('div','WCS 本步等待期限：'+time(job.wait_deadline_at)+'（包含流程暫停時間）',body,'job-wait-clock');
    txt('div','RCS 子任務：'+(job.task_ids.join('、')||'尚未建立；已在站點時會省略原地移動'),body,'job-children');
    if(job.cancel_requested_at){const cancel=txt('div','',body,'job-cancel-info');txt('strong','取消處理：'+({REQUESTED:'已提出要求',STOPPING:'正在協調停止',VERIFYING:'確認最終結果',MANUAL_REVIEW:'待人工對帳',DONE:'已取消',MANUALLY_RESOLVED:'人工確認已結案',TOO_LATE:'交接已完成，未撤銷'}[job.cancel_phase]||'處理中'),cancel);txt('div','提出 '+time(job.cancel_requested_at)+(job.canceled_at?' ／ 取消確認 '+time(job.canceled_at):''),cancel,'mono');if(job.cancel_reason)txt('div','原因：'+job.cancel_reason,cancel);}
    if(job.recovery){const info=txt('div','',body,'job-recovery-info'),r=job.recovery;txt('strong','人工復歸：'+({REQUESTED:'已保存確認',VERIFYING:'核對中',BLOCKED:'尚未完成，可用原內容重試',DONE:'已完成'}[r.state]||r.state),info);txt('div','處理人：'+r.confirmation.operator+' ／ 復歸位置：'+(r.confirmation.target||(job.vehicle_id?'維持場域原位（自訂地圖）':'未指派車輛')),info);txt('div',r.confirmation.note,info);txt('div','提出 '+time(r.requested_at)+(r.resolved_at?' ／ 完成 '+time(r.resolved_at):''),info,'mono');}
    if(job.continuations?.length){const info=txt('div','',body,'job-recovery-info');for(const a of job.continuations){txt('strong','人工接續：'+({DONE:'已接續',BLOCKED:'尚未通過核對',REQUESTED:'已保存確認',VERIFYING:'核對中'}[a.state]||a.state)+' · '+(steps[a.step]||a.step),info);txt('div',a.confirmation.operator+' · '+a.confirmation.note,info);txt('div','提出 '+time(a.requested_at)+(a.resumed_at?' ／ 接續 '+time(a.resumed_at):''),info);if(a.original_alarm)txt('div','原異常：'+a.original_alarm.code,info);}}
    const bottom=txt('div','',body,'job-bottom'),details=document.createElement('details');details.open=openHistory.has(job.id);details.ontoggle=()=>details.open?openHistory.add(job.id):openHistory.delete(job.id);bottom.append(details);txt('summary','流程時間點',details);const timeline=txt('ol','',details,'job-history');
    job.events.forEach(event=>{const item=txt('li',event.message,timeline);txt('time',time(event.at),item);});
    if(!['COMPLETED','CANCELED','CANCELING','RECOVERING','RESUMING','INTERRUPTED'].includes(job.status)){
      const button=txt('button',job.paused?'繼續流程':'暫停後續步驟',bottom,'button');button.type='button';
      button.onclick=async()=>{button.disabled=true;try{await api('/api/jobs/'+encodeURIComponent(job.id)+'/pause',{paused:!job.paused});actionError='';}catch(error){actionError=error.message;}jobKey='';await refresh();};
    }
    if(job.status==='INTERRUPTED'&&!job.cancel_requested_at&&['WAIT_SOURCE','WAIT_DEST','PICK','DROP'].includes(job.step)){const b=txt('button','確認異常後繼續',bottom,'button primary');b.type='button';b.onclick=()=>openContinue(job);}
    if(job.status==='INTERRUPTED'&&job.cancel_requested_at){const button=txt('button',job.recovery?'重試人工復歸':'人工確認與模擬復歸',bottom,'button primary');button.type='button';button.onclick=()=>openRecovery(job);}
    if(!['COMPLETED','CANCELED'].includes(job.status)&&!job.cancel_requested_at){const button=txt('button','取消整張作業',bottom,'button danger');button.type='button';button.onclick=async()=>{button.disabled=true;try{await api('/api/jobs/'+encodeURIComponent(job.id)+'/cancel',{reason:'操作員從 WCS 頁面取消整張作業'});actionError='';}catch(error){actionError=error.message;}jobKey='';await refresh();};}
  });
}
const SOURCE_LABELS={SIM:'本機模擬 SIM',HTTP_API:'外部 HTTP API',MODBUS_TCP:'Modbus TCP',TCP_SOCKET:'TCP Socket',OPC_UA:'OPC UA'};
const ROLE_LABELS={PICK_INTERLOCK:'取料互鎖',DROP_INTERLOCK:'放料互鎖',BOTH_INTERLOCK:'取放互鎖',FAULT:'異常急停',MONITOR:'僅監控',HANDSHAKE_OUT:'DO 交接輸出'};
const SIGNAL_PRESETS={
  STANDARD:[
    {key:'material_ready',label:'有料信號',direction:'DI',address:'coil:0',role:'PICK_INTERLOCK',inverted:false},
    {key:'can_receive',label:'可收料信號',direction:'DI',address:'coil:1',role:'DROP_INTERLOCK',inverted:false},
    {key:'fault',label:'設備故障',direction:'DI',address:'coil:2',role:'FAULT',inverted:false},
  ],
  ROLLER:[
    {key:'material_ready',label:'有料信號',direction:'DI',address:'coil:0',role:'PICK_INTERLOCK',inverted:false},
    {key:'can_receive',label:'可收料信號',direction:'DI',address:'coil:1',role:'DROP_INTERLOCK',inverted:false},
    {key:'fault',label:'設備故障',direction:'DI',address:'coil:2',role:'FAULT',inverted:false},
    {key:'auto_mode',label:'機台自動模式',direction:'DI',address:'coil:3',role:'BOTH_INTERLOCK',inverted:false},
    {key:'safety_ok',label:'安全光柵正常',direction:'DI',address:'coil:4',role:'BOTH_INTERLOCK',inverted:false},
    {key:'pallet_in_place',label:'載具到位感測',direction:'DI',address:'coil:5',role:'MONITOR',inverted:false},
    {key:'conveyor_busy',label:'滾筒運轉中',direction:'DI',address:'coil:6',role:'MONITOR',inverted:false},
    {key:'conveyor_run_cmd',label:'啟動滾筒輸出',direction:'DO',address:'coil:10',role:'HANDSHAKE_OUT',inverted:false},
  ],
  OVEN:[
    {key:'material_ready',label:'有料信號',direction:'DI',data_type:'BOOL',address:'coil:0',role:'PICK_INTERLOCK',inverted:false},
    {key:'can_receive',label:'可收料信號',direction:'DI',data_type:'BOOL',address:'coil:1',role:'DROP_INTERLOCK',inverted:false},
    {key:'fault',label:'設備故障',direction:'DI',data_type:'BOOL',address:'coil:2',role:'FAULT',inverted:false},
    {key:'door_open',label:'爐門全開',direction:'DI',data_type:'BOOL',address:'coil:3',role:'BOTH_INTERLOCK',inverted:false},
    {key:'oven_temp',label:'烤箱溫度',direction:'AI',data_type:'INT16',address:'reg:100',role:'BOTH_INTERLOCK',scale:0.1,decimals:1,unit:'°C',word_order:'CDAB',compare_op:'<=',threshold:50},
    {key:'open_door_cmd',label:'開門指令輸出',direction:'DO',data_type:'BOOL',address:'coil:10',role:'HANDSHAKE_OUT',inverted:false},
  ],
  ELEVATOR:[
    {key:'material_ready',label:'有料信號',direction:'DI',data_type:'BOOL',address:'coil:0',role:'PICK_INTERLOCK',inverted:false},
    {key:'can_receive',label:'可收料信號',direction:'DI',data_type:'BOOL',address:'coil:1',role:'DROP_INTERLOCK',inverted:false},
    {key:'fault',label:'電梯異常',direction:'DI',data_type:'BOOL',address:'coil:2',role:'FAULT',inverted:false},
    {key:'current_floor',label:'目前樓層',direction:'AI',data_type:'UINT16',address:'reg:200',role:'BOTH_INTERLOCK',scale:1,decimals:0,unit:'樓',word_order:'CDAB',compare_op:'==',threshold:2},
    {key:'target_floor',label:'呼叫目標樓層',direction:'AO',data_type:'UINT16',address:'reg:210',role:'HANDSHAKE_OUT',scale:1,decimals:0,unit:'樓',word_order:'CDAB',compare_op:'',threshold:null},
  ],
};
let esCurrentPreset='';
function sourceForStation(eq,stationId){
  const found=(eq?.sources||[]).find(s=>s.station_id===stationId);
  return found||{station_id:stationId,source_type:'SIM',preset:'',host:'',port:0,unit_id:1,poll_ms:1000,signals:[],points:{},note:'',enabled:true};
}
function evalNumCmp(val,op,th){
  if(!op||th===null||th===undefined||!Number.isFinite(Number(th)))return null;
  const t=Number(th),eps=1e-6;
  if(op==='<=')return val<=t+eps;
  if(op==='>=')return val>=t-eps;
  if(op==='==')return Math.abs(val-t)<=eps;
  if(op==='!=')return Math.abs(val-t)>eps;
  if(op==='<')return val<t-eps;
  if(op==='>')return val>t+eps;
  return null;
}
function fmtNumVal(val,decimals,unit){
  const p=Math.max(0,Math.min(6,Number(decimals||0)));
  return Number(val).toFixed(p)+(unit?(' '+unit):'');
}
function appendSignalEditorRow(sig={}){
  const list=el('es-signals-list');
  const row=document.createElement('div');
  row.className='es-sig-row';
  const dt=(sig.data_type||'BOOL').toUpperCase();
  const dir=(sig.direction||'DI').toUpperCase();
  const isNum=dt!=='BOOL';
  const is32=['UINT32','INT32','FLOAT32'].includes(dt);
  const escAttr=v=>String(v??'').replace(/"/g,'&quot;');
  row.innerHTML=`<div class="es-sig-main">`
    +`<input class="es-s-label" placeholder="中文名稱" value="${escAttr(sig.label)}" required>`
    +`<input class="es-s-key" placeholder="英文 key" value="${escAttr(sig.key)}" required>`
    +`<select class="es-s-dir"><option value="DI"${dir==='DI'?' selected':''}>DI</option><option value="DO"${dir==='DO'?' selected':''}>DO</option><option value="AI"${dir==='AI'?' selected':''}>AI</option><option value="AO"${dir==='AO'?' selected':''}>AO</option></select>`
    +`<select class="es-s-dtype"><option value="BOOL"${dt==='BOOL'?' selected':''}>BOOL</option><option value="UINT16"${dt==='UINT16'?' selected':''}>UINT16</option><option value="INT16"${dt==='INT16'?' selected':''}>INT16</option><option value="UINT32"${dt==='UINT32'?' selected':''}>UINT32</option><option value="INT32"${dt==='INT32'?' selected':''}>INT32</option><option value="FLOAT32"${dt==='FLOAT32'?' selected':''}>FLOAT32</option></select>`
    +`<input class="es-s-addr" placeholder="coil:0 / reg:100" value="${escAttr(sig.address)}">`
    +`<select class="es-s-role">`
    +`<option value="PICK_INTERLOCK"${sig.role==='PICK_INTERLOCK'?' selected':''}>取料互鎖</option>`
    +`<option value="DROP_INTERLOCK"${sig.role==='DROP_INTERLOCK'?' selected':''}>放料互鎖</option>`
    +`<option value="BOTH_INTERLOCK"${sig.role==='BOTH_INTERLOCK'?' selected':''}>取放互鎖</option>`
    +`<option value="FAULT"${sig.role==='FAULT'?' selected':''}>異常急停</option>`
    +`<option value="MONITOR"${!sig.role||sig.role==='MONITOR'?' selected':''}>僅監控</option>`
    +`<option value="HANDSHAKE_OUT"${sig.role==='HANDSHAKE_OUT'?' selected':''}>輸出指令</option>`
    +`</select>`
    +`<button type="button" class="es-sig-del" title="刪除此訊號點">✕</button>`
    +`</div>`
    +`<div class="es-sig-num"${isNum?'':' hidden'}>`
    +`<label>縮放倍率<input class="es-s-scale" type="number" step="any" value="${escAttr(sig.scale??1)}"></label>`
    +`<label>小數位<input class="es-s-dec" type="number" min="0" max="6" value="${escAttr(sig.decimals??0)}"></label>`
    +`<label>單位<input class="es-s-unit" placeholder="°C / 樓 / MPa" value="${escAttr(sig.unit)}"></label>`
    +`<label class="es-wo-wrap"${is32?'':' hidden'}>32位字序<select class="es-s-wo"><option value="CDAB"${(sig.word_order||'CDAB')==='CDAB'?' selected':''}>CDAB</option><option value="ABCD"${sig.word_order==='ABCD'?' selected':''}>ABCD</option><option value="BADC"${sig.word_order==='BADC'?' selected':''}>BADC</option><option value="DCBA"${sig.word_order==='DCBA'?' selected':''}>DCBA</option></select></label>`
    +`<label>互鎖條件<select class="es-s-op"><option value=""${!sig.compare_op?' selected':''}>無條件</option><option value="<="${sig.compare_op==='<='?' selected':''}>&lt;=</option><option value=">="${sig.compare_op==='>='?' selected':''}>&gt;=</option><option value="=="${sig.compare_op==='=='?' selected':''}>==</option><option value="!="${sig.compare_op==='!='?' selected':''}>!=</option><option value="<"${sig.compare_op==='<'?' selected':''}>&lt;</option><option value=">"${sig.compare_op==='>'?' selected':''}>&gt;</option></select></label>`
    +`<label>門檻值<input class="es-s-th" type="number" step="any" placeholder="50" value="${sig.threshold!=null?escAttr(sig.threshold):''}"></label>`
    +`</div>`
    +`<label class="es-nc-wrap"${isNum?' hidden':''} title="反相（B 接點 / 正常為 OFF）"><input type="checkbox" class="es-s-inv"${sig.inverted?' checked':''}>反相 B 接點（NC）</label>`;
  const dtSel=row.querySelector('.es-s-dtype'),dirSel=row.querySelector('.es-s-dir'),numBox=row.querySelector('.es-sig-num'),ncWrap=row.querySelector('.es-nc-wrap'),woWrap=row.querySelector('.es-wo-wrap');
  dtSel.onchange=()=>{
    const d=dtSel.value,num=d!=='BOOL';
    numBox.hidden=!num;ncWrap.hidden=num;
    woWrap.hidden=!['UINT32','INT32','FLOAT32'].includes(d);
    if(num&&dirSel.value==='DI')dirSel.value='AI';
    else if(num&&dirSel.value==='DO')dirSel.value='AO';
    else if(!num&&dirSel.value==='AI')dirSel.value='DI';
    else if(!num&&dirSel.value==='AO')dirSel.value='DO';
  };
  row.querySelector('.es-sig-del').onclick=()=>row.remove();
  list.append(row);
}
function renderSignalEditorRows(signals){
  const list=el('es-signals-list');
  list.replaceChildren();
  const rows=(signals&&signals.length)?signals:SIGNAL_PRESETS.STANDARD;
  rows.forEach(s=>appendSignalEditorRow(s));
}
function collectSignalEditorRows(){
  return [...el('es-signals-list').querySelectorAll('.es-sig-row')].map(row=>{
    const dt=row.querySelector('.es-s-dtype').value;
    const thRaw=row.querySelector('.es-s-th').value.trim();
    return {
      label:row.querySelector('.es-s-label').value.trim(),
      key:row.querySelector('.es-s-key').value.trim(),
      direction:row.querySelector('.es-s-dir').value,
      data_type:dt,
      address:row.querySelector('.es-s-addr').value.trim(),
      role:row.querySelector('.es-s-role').value,
      inverted:dt==='BOOL'?row.querySelector('.es-s-inv').checked:false,
      scale:Number(row.querySelector('.es-s-scale').value||1)||1,
      decimals:Number(row.querySelector('.es-s-dec').value||0)||0,
      unit:row.querySelector('.es-s-unit').value.trim(),
      word_order:row.querySelector('.es-s-wo').value||'CDAB',
      compare_op:dt==='BOOL'?'':row.querySelector('.es-s-op').value,
      threshold:(dt!=='BOOL'&&thRaw!=='')?Number(thRaw):null,
    };
  }).filter(s=>s.key);
}
function updateSourceDialogVisibility(){
  const t=el('es-type').value;
  el('es-http-hint').hidden=t!=='HTTP_API';
  el('es-conn-box').hidden=t==='SIM'||t==='HTTP_API';
  el('es-unit-wrap').hidden=t!=='MODBUS_TCP';
}
function renderCustomTemplatesBar(templatesList){
  const bar=el('es-custom-templates');
  if(!bar)return;
  const list=templatesList||(equipment()?.templates)||[];
  bar.hidden=!list.length;
  bar.replaceChildren();
  if(!list.length)return;
  txt('span','自訂模板：',bar);
  list.forEach(tpl=>{
    const chip=txt('span','',bar,'es-tpl-chip');
    const apply=txt('button',tpl.name+'（'+(tpl.signals?.length||0)+'點）',chip);
    apply.type='button';
    apply.title='套用自訂模板「'+tpl.name+'」';
    apply.onclick=()=>{
      esCurrentPreset=tpl.name;
      renderSignalEditorRows(tpl.signals||[]);
      showEsTplMsg('已套用自訂模板「'+tpl.name+'」，可微調後按「儲存至 ecs-sources.json」或「批次套用至多站」。');
    };
    const del=txt('button','✕',chip,'es-tpl-del');
    del.type='button';
    del.title='刪除自訂模板「'+tpl.name+'」';
    del.onclick=async()=>{
      el('es-error').hidden=true;
      try{
        const res=await api('/api/equipment/sources',{action:'delete_template',name:tpl.name});
        if(equipment())equipment().templates=res.templates||[];
        renderCustomTemplatesBar(res.templates||[]);
        showEsTplMsg(res.message||'已刪除自訂模板');
      }catch(err){el('es-error').hidden=false;el('es-error').textContent=err.message;}
    };
  });
}
function showEsTplMsg(text){
  const m=el('es-tpl-msg');
  if(!m)return;
  m.hidden=!text;
  m.textContent=text||'';
}
function renderBatchStationCheckboxes(currentSid){
  const box=el('es-batch-stations');
  if(!box)return;
  box.replaceChildren();
  const devs=equipment()?.devices||[];
  devs.forEach(d=>{
    const lab=document.createElement('label');
    const cb=document.createElement('input');
    cb.type='checkbox';cb.value=d.id;cb.checked=d.id===currentSid;
    lab.append(cb,document.createTextNode(d.id));
    box.append(lab);
  });
}
function openEcsSourceDialog(stationId=null){
  const dlg=el('ecs-source-dialog');
  if(!dlg||service!=='ecs')return;
  const eq=equipment();
  const devs=eq?.devices||[];
  const sel=el('es-station');
  sel.replaceChildren();
  devs.forEach(d=>{
    const o=document.createElement('option');
    o.value=d.id;
    o.textContent=(stationNames[d.id]&&stationNames[d.id]!==d.id)?(d.id+' · '+stationNames[d.id]):d.id;
    sel.append(o);
  });
  if(stationId&&!devs.some(d=>d.id===stationId)){
    const o=document.createElement('option');o.value=stationId;o.textContent=stationId;sel.append(o);
  }
  const targetId=stationId||(devs[0]?.id||'');
  if(targetId)sel.value=targetId;
  const loadStationIntoForm=sid=>{
    const src=sourceForStation(equipment(),sid);
    const hasCustom=(equipment()?.sources||[]).some(s=>s.station_id===sid);
    esCurrentPreset=src.preset||'';
    el('es-title').textContent='設定訊號來源與點位：'+sid;
    el('es-type').value=src.source_type||'SIM';
    el('es-host').value=src.host||'';
    el('es-port').value=src.port||(src.source_type==='MODBUS_TCP'?502:src.source_type==='OPC_UA'?4840:8080);
    el('es-unit').value=src.unit_id||1;
    el('es-poll').value=src.poll_ms||1000;
    renderSignalEditorRows(src.signals);
    renderCustomTemplatesBar();
    renderBatchStationCheckboxes(sid);
    el('es-note').value=src.note||'';
    el('es-error').hidden=true;
    if(el('es-save-tpl-bar'))el('es-save-tpl-bar').hidden=true;
    if(el('es-batch-box'))el('es-batch-box').hidden=true;
    showEsTplMsg('');
    el('es-reset-sim').hidden=!hasCustom;
    updateSourceDialogVisibility();
  };
  sel.onchange=()=>loadStationIntoForm(sel.value);
  loadStationIntoForm(targetId);
  dlg.showModal();
}
document.querySelectorAll('[data-es-preset]').forEach(btn=>{
  btn.onclick=()=>{
    const name=btn.dataset.esPreset;
    if(SIGNAL_PRESETS[name]){esCurrentPreset=name;renderSignalEditorRows(SIGNAL_PRESETS[name]);showEsTplMsg('已套用內建模板：'+btn.textContent);}
  };
});
if(el('es-save-tpl-btn'))el('es-save-tpl-btn').onclick=()=>{
  el('es-save-tpl-bar').hidden=!el('es-save-tpl-bar').hidden;
  if(!el('es-save-tpl-bar').hidden){el('es-batch-box').hidden=true;el('es-tpl-name').focus();}
};
if(el('es-tpl-cancel'))el('es-tpl-cancel').onclick=()=>{el('es-save-tpl-bar').hidden=true;};
if(el('es-tpl-confirm'))el('es-tpl-confirm').onclick=async()=>{
  el('es-error').hidden=true;
  const name=el('es-tpl-name').value.trim();
  const signals=collectSignalEditorRows();
  try{
    const res=await api('/api/equipment/sources',{action:'save_template',name,signals});
    if(equipment())equipment().templates=res.templates||[];
    esCurrentPreset=name;
    renderCustomTemplatesBar(res.templates||[]);
    el('es-tpl-name').value='';
    el('es-save-tpl-bar').hidden=true;
    showEsTplMsg(res.message||('已存為自訂模板「'+name+'」'));
  }catch(err){el('es-error').hidden=false;el('es-error').textContent=err.message;}
};
if(el('es-batch-btn'))el('es-batch-btn').onclick=()=>{
  el('es-batch-box').hidden=!el('es-batch-box').hidden;
  if(!el('es-batch-box').hidden){el('es-save-tpl-bar').hidden=true;renderBatchStationCheckboxes(el('es-station').value);}
};
if(el('es-batch-cancel'))el('es-batch-cancel').onclick=()=>{el('es-batch-box').hidden=true;};
if(el('es-batch-all'))el('es-batch-all').onclick=()=>{el('es-batch-stations').querySelectorAll('input[type=checkbox]').forEach(c=>c.checked=true);};
if(el('es-batch-none'))el('es-batch-none').onclick=()=>{el('es-batch-stations').querySelectorAll('input[type=checkbox]').forEach(c=>c.checked=false);};
if(el('es-batch-apply'))el('es-batch-apply').onclick=async()=>{
  el('es-error').hidden=true;
  const station_ids=[...el('es-batch-stations').querySelectorAll('input[type=checkbox]:checked')].map(c=>c.value);
  const signals=collectSignalEditorRows();
  try{
    const res=await api('/api/equipment/sources',{action:'batch_apply',station_ids,preset:esCurrentPreset,signals});
    el('es-batch-box').hidden=true;
    showEsTplMsg(res.message||'已批次套用完成');
    deviceKey='';await refresh();
  }catch(err){el('es-error').hidden=false;el('es-error').textContent=err.message;}
};
if(el('es-add-signal'))el('es-add-signal').onclick=()=>appendSignalEditorRow({label:'',key:'custom_io_'+(el('es-signals-list').children.length+1),direction:'DI',address:'',role:'BOTH_INTERLOCK',inverted:false});
if(el('ecs-source-add-btn'))el('ecs-source-add-btn').onclick=()=>openEcsSourceDialog(null);
if(el('es-close'))el('es-close').onclick=()=>el('ecs-source-dialog').close();
if(el('es-cancel'))el('es-cancel').onclick=()=>el('ecs-source-dialog').close();
if(el('es-type'))el('es-type').onchange=()=>{
  const t=el('es-type').value;
  if(t==='MODBUS_TCP'&&(!el('es-port').value||Number(el('es-port').value)===0||Number(el('es-port').value)===4840||Number(el('es-port').value)===8080))el('es-port').value=502;
  else if(t==='OPC_UA'&&(!el('es-port').value||Number(el('es-port').value)===0||Number(el('es-port').value)===502||Number(el('es-port').value)===8080))el('es-port').value=4840;
  else if(t==='TCP_SOCKET'&&(!el('es-port').value||Number(el('es-port').value)===0||Number(el('es-port').value)===502||Number(el('es-port').value)===4840))el('es-port').value=8080;
  if(['MODBUS_TCP','TCP_SOCKET','OPC_UA'].includes(t)&&!el('es-host').value)el('es-host').value='192.168.10.201';
  updateSourceDialogVisibility();
};
if(el('es-reset-sim'))el('es-reset-sim').onclick=async()=>{
  const sid=el('es-station').value;
  el('es-error').hidden=true;
  try{
    await api('/api/equipment/sources',{action:'remove',station_id:sid});
    el('ecs-source-dialog').close();
    deviceKey='';await refresh();
  }catch(err){el('es-error').hidden=false;el('es-error').textContent=err.message;}
};
if(el('ecs-source-form'))el('ecs-source-form').onsubmit=async e=>{
  e.preventDefault();
  el('es-error').hidden=true;
  const payload={
    station_id:el('es-station').value,
    source_type:el('es-type').value,
    preset:esCurrentPreset,
    host:el('es-host').value.trim(),
    port:Number(el('es-port').value||0),
    unit_id:Number(el('es-unit').value||1),
    poll_ms:Number(el('es-poll').value||1000),
    signals:collectSignalEditorRows(),
    note:el('es-note').value.trim(),
    enabled:true,
  };
  try{
    await api('/api/equipment/sources',payload);
    el('ecs-source-dialog').close();
    deviceKey='';await refresh();
  }catch(err){el('es-error').hidden=false;el('es-error').textContent=err.message;}
};
function renderDevices(){
  syncStationNamesFromEquipment();
  const eq=equipment();
  const query=el('device-search').value.trim().toLowerCase(),filter=el('device-filter').value,srcFilter=el('device-source-filter')?.value||'all',operations=eq?.interactions||[];
  const devices=(eq?.devices||[]).filter(device=>{
    const related=operations.filter(op=>op.station===device.id);
    const src=sourceForStation(eq,device.id);
    const isExt=src.source_type!=='SIM';
    const srcOk=srcFilter==='all'||(srcFilter==='sim'?!isExt:isExt);
    return srcOk&&(filter==='all'||(filter==='attention'?device.fault||related.some(op=>uncertainStatuses.includes(op.status)&&!reviewed(op,eq)):related.some(op=>['REQUESTED','ALLOWED'].includes(op.status))))
      &&[device.id,stationNames[device.id],src.source_type,src.host,src.note].join(' ').toLowerCase().includes(query);
  });
  const extCount=(eq?.devices||[]).filter(d=>sourceForStation(eq,d.id).source_type!=='SIM').length;
  const mapTag=eq?.active_map_name?('地圖：'+(eq.active_map_id?('版本 '+eq.active_map_id+' · '):'')+eq.active_map_name+' ｜ '):'';
  el('device-count').textContent=mapTag+'符合 '+devices.length+' 個設備（外部來源 '+extCount+' 站）';
  if(service==='ecs'&&!el('ecs-batch-empty')){
    const bar=el('device-count').parentElement;
    if(bar){
      const bEmpty=txt('button','全部設為無料',bar,'button');bEmpty.id='ecs-batch-empty';bEmpty.type='button';
      bEmpty.onclick=async()=>{bEmpty.disabled=true;try{await api('/api/equipment/sim/batch-material',{material_ready:false});deviceKey='';await refresh();}finally{bEmpty.disabled=false;}};
      const bFull=txt('button','全部設為有料',bar,'button');bFull.id='ecs-batch-full';bFull.type='button';
      bFull.onclick=async()=>{bFull.disabled=true;try{await api('/api/equipment/sim/batch-material',{material_ready:true});deviceKey='';await refresh();}finally{bFull.disabled=false;}};
    }
  }
  const key=JSON.stringify([eq?.active_map_id,eq?.active_map_name,devices,eq?.sources||[],operations.filter(op=>uncertainStatuses.includes(op.status)).map(op=>op.station),eq?.storage_error,eq?.reconciliations,eq?.confirmed_results]);if(deviceKey===key)return;deviceKey=key;
  const list=el('devices');list.replaceChildren();if(!devices.length){empty(list,eq?'沒有符合條件的設備。':'ECS 尚未連線，暫無設備資料。');return;}
  devices.forEach(device=>{
    const uncertain=operations.some(op=>op.station===device.id&&uncertainStatuses.includes(op.status)&&!reviewed(op,eq));
    const src=sourceForStation(eq,device.id);
    const isExt=src.source_type!=='SIM';
    const customMap=device.custom_signals||{};
    const numMap=device.numeric_signals||{};
    const extraSigs=(src.signals||[]).filter(s=>!['material_ready','can_receive','fault'].includes(s.key));
    const customFault=extraSigs.some(s=>{
      if(s.role!=='FAULT'||!['DI','AI'].includes(s.direction||'DI'))return false;
      if((s.data_type||'BOOL')==='BOOL')return s.inverted?!customMap[s.key]:Boolean(customMap[s.key]);
      if(numMap[s.key]===undefined)return false;
      return evalNumCmp(numMap[s.key]*(s.scale||1),s.compare_op,s.threshold)===true;
    });
    const hasFault=device.fault||customFault;
    const card=txt('article','',list,'equipment-card'+(hasFault||uncertain?' has-fault':''));card.dataset.station=device.id;
    const head=txt('div','',card,'equipment-card-head'),identity=txt('div','',head);
    txt('h3',stationNames[device.id]||device.id,identity);
    txt('span',device.id+(src.note?' · '+src.note:''),identity,'station-id');
    txt('span',(SOURCE_LABELS[src.source_type]||src.source_type)+(extraSigs.length?` · +${extraSigs.length} 自訂點`:''),identity,'source-pill src-'+src.source_type);
    pill(head,hasFault?'fault':uncertain?'INTERRUPTED':'healthy',hasFault?'故障':uncertain?'待確認':'正常');
    const signals=txt('div','',card,'equipment-signals');
    for(const [key,label,on,off] of [['material_ready','有料信號','有料','無料'],['can_receive','收料允許','允許','未允許'],['fault','設備故障','故障','正常'],['auto_complete','交接完成模式','自動完成','手動等待']]){
      const active=!!device[key],row=txt(service==='ecs'?'button':'div','',signals,(service==='ecs'?'signal-toggle':'signal-row')+(key==='fault'&&active?' alert':active?' active':''));txt('span',label,row);
      const valWrap=txt('span','',row,'signal-value-wrap');
      txt('span',active?on:off,valWrap,'signal-value');
      if(service==='ecs'){
        const sw=txt('span','',valWrap,'ui-switch'+(key==='fault'&&active?' is-alert':active?' is-on':''));
        sw.setAttribute('aria-hidden','true');
        txt('span','',sw,'ui-switch-thumb');
        row.type='button';row.setAttribute('aria-pressed',String(active));row.disabled=!!eq.storage_error;
        row.onclick=async()=>{if(pendingDevices.has(device.id))return;pendingDevices.add(device.id);row.disabled=true;try{await api('/api/equipment/sim/signals',{...device,[key]:!active});actionError='';}catch(error){actionError=error.message;}finally{pendingDevices.delete(device.id);deviceKey='';await refresh();}};
      }
    }
    extraSigs.forEach(sig=>{
      const dt=(sig.data_type||'BOOL').toUpperCase();
      if(dt!=='BOOL'){
        const hasVal=numMap[sig.key]!==undefined;
        const rawVal=hasVal?Number(numMap[sig.key]):null;
        const scale=Number(sig.scale||1)||1;
        const scaled=hasVal?rawVal*scale:null;
        const cmp=hasVal?evalNumCmp(scaled,sig.compare_op,sig.threshold):null;
        const isAlert=(sig.role==='FAULT'&&cmp===true)||(sig.role!=='FAULT'&&sig.role!=='MONITOR'&&sig.role!=='HANDSHAKE_OUT'&&cmp===false);
        const isOk=(sig.role!=='FAULT'&&cmp===true);
        const box=txt('div','',signals,'signal-num-row'+(isAlert?' alert':isOk?' active':''));
        const top=txt('div','',box,'signal-num-top');
        const left=txt('span','',top);
        txt('span',sig.direction||'AI',left,'sig-dir '+(sig.direction||'AI'));
        left.append(document.createTextNode(sig.label||sig.key));
        const condTxt=(sig.compare_op&&sig.threshold!=null)?` · 條件 ${sig.compare_op} ${fmtNumVal(sig.threshold,sig.decimals,sig.unit)}`:'';
        const scaleTxt=scale!==1?` · ×${scale}`:'';
        txt('span',`${dt}${sig.address?' · '+sig.address:''}${scaleTxt}${condTxt}`,left,'sig-sub');
        const numValEl=txt('span','',top,'signal-num-val');
        if(hasVal){
          const dec=Number(sig.decimals||0);
          const suf=sig.unit?' '+sig.unit:'';
          if(window.UiMotion)window.UiMotion.setNumber(numValEl,scaled,{decimals:dec,suffix:suf});
          else numValEl.textContent=fmtNumVal(scaled,sig.decimals,sig.unit);
        } else {
          numValEl.textContent='未回報';
        }
        if(service==='ecs'){
          const edit=txt('div','',box,'signal-num-edit');
          const inp=document.createElement('input');
          inp.type='number';inp.step=dt==='FLOAT32'?'any':'1';
          inp.placeholder=scale!==1?`原始 PLC 值（×${scale}）`:`輸入 ${dt} 數值`;
          if(hasVal)inp.value=String(rawVal);
          const applyBtn=txt('button','套用',edit,'button');applyBtn.type='button';
          edit.prepend(inp);
          applyBtn.onclick=async()=>{
            const parsed=Number(inp.value);
            if(inp.value.trim()===''||!Number.isFinite(parsed)){actionError='請輸入有效數值';renderError();return;}
            if(pendingDevices.has(device.id))return;pendingDevices.add(device.id);applyBtn.disabled=true;
            try{await api('/api/equipment/sim/signals',{...device,numeric_signals:{...numMap,[sig.key]:parsed}});actionError='';}
            catch(error){actionError=error.message;renderError();}
            finally{pendingDevices.delete(device.id);deviceKey='';await refresh();}
          };
        }
        return;
      }
      const raw=Boolean(customMap[sig.key]);
      const eff=sig.inverted?!raw:raw;
      const isAlert=sig.role==='FAULT'&&eff;
      const row=txt(service==='ecs'?'button':'div','',signals,(service==='ecs'?'signal-toggle':'signal-row')+(isAlert?' alert':eff?' active':''));
      const left=txt('span','',row);
      txt('span',sig.direction||'DI',left,'sig-dir '+(sig.direction||'DI'));
      left.append(document.createTextNode(sig.label||sig.key));
      txt('span',(ROLE_LABELS[sig.role]||sig.role)+(sig.address?' · '+sig.address:'')+(sig.inverted?' · NC':''),left,'sig-sub');
      const cValWrap=txt('span','',row,'signal-value-wrap');
      txt('span',raw?'ON':'OFF',cValWrap,'signal-value');
      if(service==='ecs'){
        const sw=txt('span','',cValWrap,'ui-switch'+(isAlert?' is-alert':eff?' is-on':''));
        sw.setAttribute('aria-hidden','true');
        txt('span','',sw,'ui-switch-thumb');
        row.type='button';row.setAttribute('aria-pressed',String(raw));row.disabled=!!eq.storage_error;
        row.onclick=async()=>{
          if(pendingDevices.has(device.id))return;pendingDevices.add(device.id);row.disabled=true;
          try{await api('/api/equipment/sim/signals',{...device,custom_signals:{...customMap,[sig.key]:!raw}});actionError='';}
          catch(error){actionError=error.message;}
          finally{pendingDevices.delete(device.id);deviceKey='';await refresh();}
        };
      }
    });
    if(isExt){
      const meta=txt('div','',card,'source-meta-box');
      const ep=src.source_type==='HTTP_API'?'外部推播：POST /api/equipment/external/signals':(`${src.host}:${src.port}`+(src.source_type==='MODBUS_TCP'?` (Unit ${src.unit_id})`:'')+` · 輪詢 ${src.poll_ms}ms`);
      txt('div',ep,meta,'mono');
    }
    const foot=txt('div','',card,'equipment-card-foot');
    txt('span',service==='ecs'?(isExt?'外部訊號來源（可手動測試切換）':'本機模擬信號 · 不寫入 PLC'):'唯讀設備狀態 · 請至 ECS 操作',foot,'equipment-mode');
    if(service==='ecs'){
      const cfgBtn=txt('button','設定來源與點位',foot,'button');
      cfgBtn.type='button';
      cfgBtn.onclick=()=>openEcsSourceDialog(device.id);
    }
  });
}
function renderInteractions(){
  const allOps=equipment()?.interactions||[];
  const dateVal=el('interaction-date')?.value||'';
  const qVal=(el('interaction-search')?.value||'').trim().toLowerCase();
  const hasFilter=Boolean(dateVal||qVal);
  const filtered=allOps.filter(op=>{
    if(dateVal&&time(op.requested_at).slice(0,10)!==dateVal)return false;
    if(qVal){
      const hay=[op.station,stationNames[op.station],op.action,op.status,op.vehicle_id,op.job_id,op.command_id,op.phase].join(' ').toLowerCase();
      if(!hay.includes(qVal))return false;
    }
    return true;
  });
  const limit=hasFilter?500:50;
  const operations=filtered.slice(-limit).reverse();
  el('interaction-count').textContent=hasFilter?`符合 ${filtered.length} / ${allOps.length} 筆`:`最近 ${operations.length} / ${allOps.length} 筆`;
  const key=JSON.stringify([operations,equipment()?.reconciliations,equipment()?.confirmed_results]);if(interactionKey===key)return;interactionKey=key;
  const table=el('interactions');table.replaceChildren();if(!operations.length){const row=txt('tr','',table),cell=txt('td',hasFilter?'沒有符合篩選條件的設備握手紀錄。':'尚無設備握手紀錄。作業進入取料或放料步驟後會顯示。',row,'empty');cell.colSpan=5;return;}
  operations.forEach(op=>{
    const row=txt('tr','',table);const cell=label=>{const td=txt('td','',row);td.dataset.label=label;return txt('div','',td);};
    const station=cell('設備／動作');txt('strong',(stationNames[op.station]||op.station)+' · '+(op.action==='PICK'?'取料':'放料'),station);txt('span',op.station,station,'mono');
    pill(cell('狀態'),op.status);
    const owner=cell('車輛／作業');txt('div',op.vehicle_id,owner);txt('span',op.job_id,owner,'mono');txt('span',op.command_id,owner,'mono');
    const times=cell('時間點');times.className='interaction-times';[['請求',op.requested_at],['允許',op.allowed_at],['完成',op.completed_at],...(op.canceled_at?[['取消',op.canceled_at]]:[]),...(op.alarm?[['異常',op.alarm.occurred_at]]:[]),...(op.allow_deadline_at?[['允許期限',op.allow_deadline_at]]:[]),...(op.completion_deadline_at?[['完成期限',op.completion_deadline_at]]:[])].forEach(([label,at])=>{const line=txt('div','',times);txt('span',label,line);txt('time',time(at).replace(' +08:00',''),line);});
    const phaseCell=cell('處理說明');txt('div',op.phase,phaseCell);if(op.alarm)txt('div',op.alarm.code+' · '+op.alarm.owner+' · '+time(op.alarm.occurred_at),phaseCell,'equipment-alarm');const confirmed=(equipment()?.confirmed_results||[]).find(r=>r.command_id===op.command_id);if(confirmed)txt('div','人工確認實際已完成（原狀態保留） · '+confirmed.confirmation.operator+' · '+time(confirmed.at)+' · '+confirmed.confirmation.note,phaseCell,'job-recovery-info');const review=(equipment()?.reconciliations||[]).find(r=>r.job_id===op.job_id);if(review)txt('div','已人工對帳 · '+review.confirmation.operator+' · '+time(review.at)+' · '+review.confirmation.note,phaseCell,'job-recovery-info');
  });
}
function render(value){snapshot=value;renderTimeoutPolicy();renderError();renderMetrics();renderAttention();renderJobs();renderDevices();renderInteractions();}
async function refresh(){
  if(loading)return;loading=true;el('refresh').disabled=true;
  try{
    render(await api(service==='wcs'?'/api/dashboard':'/api/equipment'));
    el('service-light').className='online';el('service-light').textContent=(service==='wcs'?'WCS':'ECS')+' 已連線';
    el('equipment-light').hidden=service!=='wcs';el('equipment-light').className=snapshot.equipment&&!snapshot.equipment_error?'online':'offline';el('equipment-light').textContent=snapshot.equipment&&!snapshot.equipment_error?'ECS 已連線':'ECS 未連線';
    el('last-sync').textContent='最近更新 '+time(Date.now()).slice(11,19)+'（台北）';
  }catch(error){if(service==='wcs')el('attention-fresh').textContent='更新中斷：保留上次資料，等待時間與資源狀態尚未更新。';el('service-light').className='offline';el('service-light').textContent='服務連線中斷';el('error').hidden=false;el('error').textContent='無法取得最新資料：'+error.message+'。目前保留上次畫面。';}
  finally{loading=false;el('refresh').disabled=false;}
}
el('job-filter').onchange=renderJobs;el('job-search').oninput=renderJobs;if(el('job-date'))el('job-date').onchange=renderJobs;if(el('job-date-today'))el('job-date-today').onclick=()=>{el('job-date').value=time(Date.now()).slice(0,10);renderJobs();};if(el('job-date-clear'))el('job-date-clear').onclick=()=>{el('job-date').value='';el('job-search').value='';el('job-filter').value='all';renderJobs();};el('device-filter').onchange=renderDevices;if(el('device-source-filter'))el('device-source-filter').onchange=renderDevices;el('device-search').oninput=renderDevices;if(el('interaction-date'))el('interaction-date').onchange=renderInteractions;if(el('interaction-search'))el('interaction-search').oninput=renderInteractions;if(el('interaction-date-today'))el('interaction-date-today').onclick=()=>{el('interaction-date').value=time(Date.now()).slice(0,10);renderInteractions();};if(el('interaction-date-clear'))el('interaction-date-clear').onclick=()=>{el('interaction-date').value='';el('interaction-search').value='';renderInteractions();};
el('refresh').onclick=()=>{actionError='';refresh();};
async function poll(){await refresh();setTimeout(poll,1000);}poll();

let recoveryJob=null,recoveryConfirmation=null,recoveryCustomMap=false;
function isCustomMapMode(){return snapshot?.map_mode==='CUSTOM_MAP'||(snapshot?.equipment?.devices||[]).some(d=>/^TAG_|^\d+$/.test(d.id));}
function openRecovery(job){
  recoveryJob=job;const form=el('recovery-form');form.reset();recoveryConfirmation=job.recovery?.confirmation||null;
  recoveryCustomMap=isCustomMapMode();
  el('recovery-job').textContent=job.id+' · '+(job.vehicle_id||'未指派車輛');el('recovery-error').hidden=true;
  if(el('recovery-target-wrap'))el('recovery-target-wrap').hidden=recoveryCustomMap;
  if(el('recovery-custom-hint'))el('recovery-custom-hint').hidden=!recoveryCustomMap;
  if(el('recovery-sim-pos-label'))el('recovery-sim-pos-label').textContent=recoveryCustomMap
    ?'確認場域車輛維持目前 Tag 位置，僅解除作業保留（不強制傳送至舊版點位）'
    :'同意直接設定模擬車位置至所選點位（非行駛或真車控制）';
  for(const name of ['operator','note','target','vehicle_stopped','cargo_cleared','equipment_reset','roads_clear','simulation_position']){
    const field=form.elements.namedItem(name);field.disabled=!!recoveryConfirmation;
    if(recoveryConfirmation){if(field.type==='checkbox')field.checked=recoveryConfirmation[name];else field.value=recoveryConfirmation[name]||'';}
  }
  if(!job.vehicle_id||recoveryCustomMap)form.elements.namedItem('target').disabled=true;
  el('recovery-submit').disabled=false;el('recovery-submit').textContent=recoveryConfirmation?'用原確認內容重試':(recoveryCustomMap?'確認處理並解除保留':'確認處理並開始模擬復歸');el('recovery-dialog').showModal();
}
el('recovery-close').onclick=()=>el('recovery-dialog').close();
el('recovery-form').onsubmit=async event=>{
  event.preventDefault();const form=event.currentTarget;
  const confirmation=recoveryConfirmation||{request_id:crypto.randomUUID(),operator:form.elements.namedItem('operator').value.trim(),note:form.elements.namedItem('note').value.trim(),target:(recoveryJob.vehicle_id&&!recoveryCustomMap)?form.elements.namedItem('target').value:null,...Object.fromEntries(['vehicle_stopped','cargo_cleared','equipment_reset','roads_clear','simulation_position'].map(name=>[name,form.elements.namedItem(name).checked]))};
  if(!confirmation.operator.trim()||!confirmation.note.trim()||new TextEncoder().encode(confirmation.operator).length>120||new TextEncoder().encode(confirmation.note).length>1000){el('recovery-error').textContent='請填寫處理人及處理說明；處理人最多 120、說明最多 1000 個 UTF-8 位元組。';el('recovery-error').hidden=false;return;}
  recoveryConfirmation=confirmation;el('recovery-submit').disabled=true;
  for(const field of form.elements)if(field.name)field.disabled=true;
  try{await api('/api/jobs/'+encodeURIComponent(recoveryJob.id)+'/recover',confirmation);actionError='';el('recovery-dialog').close();jobKey='';await refresh();}
  catch(error){el('recovery-error').textContent=error.message+'；可用相同確認內容重試。';el('recovery-error').hidden=false;el('recovery-submit').disabled=false;el('recovery-submit').textContent='用原確認內容重試';}
};

let policyInitialized=false;
const policyFields=service==='wcs'?[['source_wait_ms','來源設備等待'],['destination_wait_ms','目的設備等待'],['equipment_response_ms','ECS 結果確認']]:[['allow_wait_ms','等設備允許'],['completion_wait_ms','等交接完成']];
function renderTimeoutPolicy(){
  const policy=snapshot?.policy;if(!policy)return;
  el('timeout-summary').textContent=policyFields.map(([key,label])=>label+' '+policy[key]/1000+' 秒').join(' ／ ');
  el('timeout-intro').textContent=service==='wcs'?'WCS 管整張作業：設備等待逾時或收到 ECS 異常後停止推進，車輛與未確認資源保持保留。':'ECS 管單次交接：允許與完成分別計時；逾時或故障後停止模擬交接，保存異常碼及發生時間。';
  if(policyInitialized)return;policyInitialized=true;
  el('timeout-fields').replaceChildren();for(const [key,label] of policyFields){const node=txt('label',label+'（秒）',el('timeout-fields'));const input=txt('input','',node);input.name=key;input.type='number';input.min=1;input.max=86400;input.step=1;input.required=true;input.value=policy[key]/1000;}
}
el('timeout-form').onsubmit=async event=>{event.preventDefault();const form=event.currentTarget;const policy=Object.fromEntries(policyFields.map(([key])=>[key,Number(form.elements.namedItem(key).value)*1000]));const button=form.querySelector('button');button.disabled=true;try{await api('/api/policy',policy);policyInitialized=false;el('timeout-result').textContent='已保存，僅套用新建立的作業／交接。';actionError='';await refresh();}catch(error){el('timeout-result').textContent=error.message;}finally{button.disabled=false;}};

let continueJob=null,continueConfirmation=null;
function openContinue(job){
  continueJob=job;const f=el('continue-form');f.reset();const last=job.continuations?.at(-1);continueConfirmation=last&&last.state==='BLOCKED'?last.confirmation:null;
  el('continue-job').textContent=job.id+' · '+(job.vehicle_id||'尚未指派車輛');
  el('continue-vehicle').textContent=job.vehicle_id?'原車已停止於原站點，未被移走或換車':'確認尚未保留用車，未執行取放料';
  const handshake=['PICK','DROP'].includes(job.step);
  el('continue-context').textContent=handshake?'停在'+steps[job.step]+'：僅支援確認實際已完成後接到下一步，不重新執行本次取放料。':'停在'+steps[job.step]+'：重新核對設備條件，保留原車及貨物後重新計時。';
  el('continue-cargo').textContent=job.step==='WAIT_SOURCE'?'確認尚未取料，無作業載貨':job.step==='DROP'?'確認已放料到目的站，原車已無料':'確認貨物仍在原車上，未卸除或轉移';
  el('continue-result-row').hidden=!handshake;f.elements.namedItem('result_completed').required=handshake;
  for(const name of ['operator','note','equipment_ready','vehicle_stopped','cargo_confirmed']){const field=f.elements.namedItem(name);field.disabled=!!continueConfirmation;if(continueConfirmation){if(field.type==='checkbox')field.checked=continueConfirmation[name];else field.value=continueConfirmation[name];}}
  f.elements.namedItem('result_completed').checked=!!continueConfirmation?.interaction_result;f.elements.namedItem('result_completed').disabled=!!continueConfirmation;
  el('continue-error').hidden=true;el('continue-submit').disabled=false;el('continue-submit').textContent=continueConfirmation?'用原確認內容重試':'確認並繼續原作業';el('continue-dialog').showModal();
}
el('continue-close').onclick=()=>el('continue-dialog').close();
el('continue-form').onsubmit=async event=>{
  event.preventDefault();const f=event.currentTarget;
  const c=continueConfirmation||{request_id:crypto.randomUUID(),operator:f.elements.namedItem('operator').value.trim(),note:f.elements.namedItem('note').value.trim(),equipment_ready:f.elements.namedItem('equipment_ready').checked,vehicle_stopped:f.elements.namedItem('vehicle_stopped').checked,cargo_confirmed:f.elements.namedItem('cargo_confirmed').checked,interaction_result:['PICK','DROP'].includes(continueJob.step)?'COMPLETED':null};
  if(!c.operator||!c.note||new TextEncoder().encode(c.operator).length>120||new TextEncoder().encode(c.note).length>1000){el('continue-error').textContent='請填寫處理人與說明，文字過長請縮短。';el('continue-error').hidden=false;return;}
  continueConfirmation=c;el('continue-submit').disabled=true;for(const field of f.elements)if(field.name)field.disabled=true;
  try{await api('/api/jobs/'+encodeURIComponent(continueJob.id)+'/continue',c);el('continue-dialog').close();actionError='';jobKey='';await refresh();}
  catch(error){el('continue-error').textContent=error.message;el('continue-error').hidden=false;el('continue-submit').disabled=false;el('continue-submit').textContent='用原確認內容重試';}
};
