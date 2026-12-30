const role='__ROLE__', ownVehicle='__VEHICLE_ID__';
const workbenchUrls=JSON.parse('__WORKBENCH_URLS__');
const $=id=>document.getElementById(id);
const names={"A": "組裝機 A", "B": "檢測機 B", "C": "清洗機 C", "WIP": "立庫出入庫", "HOME": "待命總站", "P1": "避讓點 P1", "P2": "避讓點 P2", "P3": "避讓點 P3", "CUT": "雷射切割機", "CNC": "CNC 加工機", "OVEN": "烘烤爐", "PACK": "包裝機", "CHG1": "充電站 01", "CHG2": "充電站 02", "S1": "待命席 01", "S2": "待命席 02", "I1": "空閒停車 01", "I2": "空閒停車 02"};
function stationDisplayName(id){
  if(!id)return '';
  const nodes=snapshot?.rcs?.roads?.graph?.nodes;
  if(Array.isArray(nodes)){
    const hit=nodes.find(n=>n.id===id||n.code===id);
    if(hit){
      const code=hit.code&&hit.code!==hit.id?hit.code:'';
      const label=hit.label&&hit.label!==hit.id&&hit.label!==code?hit.label:'';
      if(code&&label)return code+' · '+label+' (Tag '+hit.id+')';
      if(code)return code+' (Tag '+hit.id+')';
      if(label)return label+' (Tag '+hit.id+')';
      return 'Tag '+hit.id;
    }
  }
  return names[id]||id;
}
const coordinates={"A": [15, 25], "B": [80, 25], "C": [15, 78], "WIP": [80, 78], "HOME": [48, 52], "P1": [30, 55], "P2": [48, 64], "P3": [65, 55], "CUT": [15, 7], "CNC": [36, 7], "OVEN": [58, 7], "PACK": [80, 7], "CHG1": [96, 38], "CHG2": [96, 64], "S1": [15, 94], "S2": [36, 94], "I1": [58, 94], "I2": [80, 94]};
const taskKindLabel=(kind,jobId,chargeMove)=>chargeMove?'回充移動':kind==='MOVE' && jobId ? '作業移動子任務'
  : ({TRANSPORT:'搬運',MOVE:'點到點移動',YIELD:'自動讓位'}[kind]||kind);
const taskKindKey=(kind,jobId,chargeMove)=>chargeMove?'charge':kind==='MOVE'&&jobId?'subtask':({TRANSPORT:'transport',MOVE:'move',YIELD:'yield'}[kind]||'move');
function taskKindPill(kind,jobId,chargeMove){
  const el=document.createElement('span');
  el.className='kind-pill kind-'+taskKindKey(kind,jobId,chargeMove);
  el.textContent=taskKindLabel(kind,jobId,chargeMove);
  return el;
}
const labels={QUEUED:'等待派車',DISPATCHING:'交付車端',RUNNING:'執行中',COMPLETED:'已完成',CANCELED:'已取消',FAILED:'失敗',INTERRUPTED:'待確認'};
let fleetConfig=[{id:'CT-SIM-01',port:8212,host:'127.0.0.1',mode:'SIM',color:'#266549',enabled:true},{id:'CT-SIM-02',port:8213,host:'127.0.0.1',mode:'SIM',color:'#326b95',enabled:true},{id:'CT-SIM-03',port:8214,host:'127.0.0.1',mode:'SIM',color:'#865a1e',enabled:true}];
let fleetConfigRaw=[];
let lastFleetSelectKey='';
function syncFleetConfigFromSnapshot(s){
  const raw=Array.isArray(s?.fleet_config)&&s.fleet_config.length?s.fleet_config:null;
  if(raw){
    fleetConfigRaw=raw;
    fleetConfig=raw.filter(v=>v.enabled!==false).map(v=>({id:v.vehicle_id,port:v.port,host:v.host||'127.0.0.1',mode:v.mode||'SIM',color:v.color||'#266549',enabled:v.enabled!==false}));
  }else if(Array.isArray(s?.vehicles)&&s.vehicles.length&&role!=='agv'){
    fleetConfig=s.vehicles.map(v=>({id:v.vehicle_id,port:v.port,host:v.host||'127.0.0.1',mode:v.fleet_mode||(String(v.mode||'').includes('REAL')?'REAL':'SIM'),color:v.color||'#266549',enabled:true}));
  }
  if(role==='agv')return;
  const activeIds=fleetConfig.map(c=>c.id);
  const selKey=activeIds.join('|');
  if(selKey===lastFleetSelectKey||!activeIds.length)return;
  lastFleetSelectKey=selKey;
  const reqSel=$('requested-vehicle');
  if(reqSel){
    const cur=reqSel.value;
    reqSel.replaceChildren();
    const autoOpt=document.createElement('option');autoOpt.value='';autoOpt.textContent='RCS 自動選車';reqSel.append(autoOpt);
    activeIds.forEach(id=>{const o=document.createElement('option');o.value=id;o.textContent=id;reqSel.append(o);});
    reqSel.value=activeIds.includes(cur)?cur:'';
  }
  const obsSel=$('observe-vehicle');
  if(obsSel){
    const cur=obsSel.value||observed;
    obsSel.replaceChildren();
    activeIds.forEach(id=>{const o=document.createElement('option');o.value=id;o.textContent=id;obsSel.append(o);});
    obsSel.value=activeIds.includes(cur)?cur:activeIds[0];
    observed=obsSel.value;
  }
}
let snapshot=null,requestId=null,busy=false,observed=role==='agv'?ownVehicle:'CT-SIM-01';
const labTime=ms=>new Date(Number(ms)+8*3600000).toISOString().replace('T',' ').replace('Z',' +08:00');
const titles={central:['外部介接入口：提出任務需求','同一張佇列，由 RCS 選擇三台車中可執行的車輛。','建立搬運任務'],rcs:['RCS 調度：三台車同時執行','依任務順序，選取料點最近的空閒車；忙碌、暫停或離線的車不派單。','派車控制'],agv:[ownVehicle+'：模擬車上電腦','本頁控制 '+ownVehicle+'；另外兩台車由各自的獨立程序執行。','此頁操作車：'+ownVehicle]};
$('page-title').textContent=role==='agv'?titles[role][0]:role==='central'?'外部介接入口':'RCS 車隊調度';$('page-intro').textContent=role==='agv'?'此頁只讀取與操作本車；車隊管理請開啟 RCS。':role==='central'?'Integration Service · 接收外部需求；整張作業交 WCS，單項移動交 RCS。':'查看 WCS 作業步驟、RCS 派車、ECS 設備交接與 AGV 位置。';$('control-title').textContent=role==='agv'?titles[role][2]:'提出任務需求';
document.querySelectorAll('[data-role]').forEach(e=>e.classList.toggle('current',e.dataset.role===role));
async function api(path,body){const res=await fetch(path,body===undefined?{}:{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)});const value=await res.json();if(!res.ok)throw Error(value.error||'請求失敗');return value;}
function showToast(text,error=false){
  const stack=$('app-toast-stack');
  if(!stack||!text)return;
  const toast=document.createElement('div');
  toast.className='app-toast'+(error?' error':'');
  toast.textContent=text;
  stack.append(toast);
  while(stack.children.length>3)stack.firstElementChild.remove();
  setTimeout(()=>{
    toast.classList.add('leaving');
    setTimeout(()=>toast.remove(),220);
  },3400);
}
function message(text,error=false){$('message').hidden=false;$('message').className='message'+(error?' error':'');$('message').textContent=text;showToast(text,error);}
let mapPickNext='from',historyFilter='all',lastEbdMode=null;
function pickStationFromMap(nodeId){
  if(role==='agv'||!nodeId)return;
  const fromEl=$('from'),toEl=$('to');
  if(!fromEl||!toEl)return;
  const hasFrom=[...fromEl.options].some(o=>o.value===nodeId&&!o.disabled);
  const hasTo=[...toEl.options].some(o=>o.value===nodeId&&!o.disabled);
  if(!hasFrom&&!hasTo){
    showToast('此站點無法作為目前任務類型的起訖站。',true);
    return;
  }
  const isMove=$('task-kind')?.value==='MOVE';
  const label=stationDisplayName(nodeId);
  if(isMove){
    if(hasTo){toEl.value=nodeId;requestId=null;showToast('已選擇目的地：'+label);}
    return;
  }
  if(mapPickNext==='from'&&hasFrom){
    fromEl.value=nodeId;
    mapPickNext='to';
    requestId=null;
    showToast('已選取料站點：'+label+'（再點地圖可選放料站）');
  }else if(hasTo){
    toEl.value=nodeId;
    mapPickNext='from';
    requestId=null;
    showToast('已選放料站點：'+label);
  }
}
function light(id,online,label){$(id).className=online?'online':'offline';$(id).textContent=label;}
function status(v){if(v?.online&&v.execution_fault)return '執行故障';if(v?.online&&!v.active&&snapshot?.rcs?.job_locks?.some(l=>l.vehicle_id===v.vehicle_id))return '作業保留中';return !v?.online?'離線':v.paused?'暫停':v.waiting_for?'等待進站':v.active?'執行中':v.pending_callbacks?'等待補送回報':'待命';}
const openFleetDetails=new Set();
const fleetCards=$('fleet-cards');
if (role==='rcs') {
  $('fleet-overview').querySelector('.factory-toolbar').before(fleetCards);
  fleetCards.setAttribute('role','group');
  fleetCards.setAttribute('aria-label','即時車輛資訊');
  for (const button of document.querySelectorAll('[data-fleet-track]')) {
    button.onclick=()=>{
      const tasks=snapshot?.rcs?.tasks||[];
      const task=tasks.find(t=>button.dataset.fleetTrack.split(' ').includes(t.status));
      if (!task) return;
      setView('tracking',true);
      trackTask(task.id);
      $('tab-tracking').focus();
    };
  }
}
function flowNum(node, value, opts) {
  if (!node) return;
  if (window.UiMotion && Number.isFinite(Number(value))) {
    window.UiMotion.setNumber(node, Number(value), opts || { decimals: 0 });
  } else {
    node.textContent = value == null ? '—' : String(value);
  }
}
function batteryReading(vehicle) {
  if(Number.isFinite(vehicle.battery_percent)) return vehicle.battery_percent.toFixed(2)+'%';
  return Number.isFinite(vehicle.battery) ? vehicle.battery+'%' : '—';
}

function fleetReadings(vehicle,essential=false) {
  const list=document.createElement('dl');
  list.className='fleet-readings';
  const hasPosition=vehicle.online && Number.isFinite(vehicle.x) && Number.isFinite(vehicle.y);
  const time=vehicle.last_valid_at ?? vehicle.sample_at;
  const sample=Number.isFinite(time) ? labTime(time) : null;
  const heartbeat=Number.isFinite(vehicle.heartbeat_at)?labTime(vehicle.heartbeat_at):null;
  const heartbeatLabel={FRESH:'正常',STALE:'逾時',WAITING:'等候回報',UNSUPPORTED:'版本不符',POLL_ONLY:'使用輪詢'}[vehicle.heartbeat_status]||'—';
  const isLoaded=Boolean(vehicle.loaded)||vehicle.readiness?.cargo_state==='LOADED';
  const values=[
    ['電量',vehicle.online ? batteryReading(vehicle) : '—'],
    ['目前點位',vehicle.online ? vehicle.current_node || vehicle.station || (vehicle.road_edge ? '路段中' : '未回報') : '—'],
    ['載貨狀態',vehicle.online ? (isLoaded ? '已載貨' : '空車') : '—', null, isLoaded ? 'cargo-loaded' : ''],
  ];
  const diagnostics=[
    ['累計路程（示意單位）',vehicle.online && Number.isFinite(vehicle.distance_traveled) ? vehicle.distance_traveled.toFixed(2) : '—'],
    [vehicle.coordinate_units==='mm'?'座標 X／Y（mm）':'座標 X／Y（模擬）',hasPosition ? vehicle.x.toFixed(1)+' / '+vehicle.y.toFixed(1) : '—'],
    ['最後有效車況',sample ? sample.slice(11,23) : '—',sample],
    ['主動心跳',heartbeatLabel],
    ['最後收到心跳',heartbeat ? heartbeat.slice(11,23) : '—',heartbeat]
  ];
  if(vehicle.readiness){
    const {control_mode,safety_state,cargo_state}=vehicle.readiness;
    diagnostics.push(['控制模式',({AUTO:'自動',MANUAL:'手動',MAINTENANCE:'維修'})[control_mode]||'待確認'],
      ['安全狀態',({NORMAL:'正常',PROTECTIVE_STOP:'保護停止',EMERGENCY_STOP:'急停'})[safety_state]||'待確認'],
      ['載貨狀態',({EMPTY:'空車',LOADED:'已載貨',UNKNOWN:'待確認'})[cargo_state]||'待確認']);
  }
  for (const [name,value,fullValue,cls] of essential?values:diagnostics) {
    const item=document.createElement('div');
    const label=document.createElement('dt');
    const reading=document.createElement('dd');
    label.textContent=name;
    reading.textContent=value;
    if (cls) reading.className=cls;
    if (fullValue) reading.title=fullValue;
    item.append(label,reading);
    list.append(item);
  }
  return list;
}
function observe(id){observed=id;$('observe-vehicle').value=id;if(snapshot){renderFleet(snapshot);renderRoads(snapshot);renderFactoryIso(snapshot);}}
function fleetTaskContext(vehicle, tasks) {
  if (!vehicle?.online) return null;
  const taskId = vehicle.active?.task_id || vehicle.last_task?.task_id;
  let task = tasks.find(item=>item.id===taskId);
  const historical = !taskId && !vehicle.active;
  if (historical) {
    task = tasks.filter(item=>item.assigned_vehicle===vehicle.vehicle_id && item.timing?.completed_at)
      .reduce((latest,item)=>!latest || item.timing.completed_at>latest.timing.completed_at ? item : latest,null);
  }
  const jobId = task?.job_id;
  const parent = jobId ? workflowSnapshot?.jobs?.find(job=>job.id===jobId) : null;
  const subtask = task?.kind==='MOVE' && Boolean(jobId);
  if (historical && !subtask) return null;
  const phase = subtask && task.status==='COMPLETED'
    ? '作業移動子任務到站' : vehicle.phase;
  return {task,jobId,parent,subtask,historical,phase};
}
function isEbdMap(s=snapshot){return s?.rcs?.roads?.graph?.units==='mm';}
let lastEbdSyncKey='';
function renderFleet(s){
  const cars=s.vehicles||[],tasks=s.rcs?.tasks||[],graph=s.rcs?.roads?.graph,ebd=graph?.units==='mm';
  const ebdIds=ebd?new Set(cars.map(v=>v.vehicle_id)):null;
  const activeConfigs=fleetConfig.filter(cfg=>role==='agv'?cfg.id===ownVehicle:!ebd||(ebdIds.size?ebdIds.has(cfg.id):cfg.id==='CT-SIM-01'));
  const totalCars=activeConfigs.length;
  const count=cars.filter(v=>v.online&&activeConfigs.some(cfg=>cfg.id===v.vehicle_id)).length;
  const running=cars.filter(v=>v.online&&v.active&&activeConfigs.some(cfg=>cfg.id===v.vehicle_id)).length;
  $('fleet-summary').textContent=`${count}/${totalCars} 台連線 · ${running} 台執行中`+(ebd?'（場域模擬）':'');
  light('agv-light',count===totalCars,`AGV ${count}/${totalCars} 台連線`);
  const focus=document.activeElement;
  const focusedCar=fleetCards.contains(focus)?focus.closest('[data-vehicle]')?.dataset.vehicle:null;
  const focusedAction=focusedCar?focus.dataset.fleetAction:null;
  const nextCards=document.createDocumentFragment();
  if (role==='rcs') {
    $('fleet-dispatch-summary').textContent=s.rcs
      ? (s.rcs.auto_dispatch?'自動派車開啟':'自動派車暫停')+' · '+cars.filter(v=>v.dispatch_eligible).length+' 台可派車'+(ebd?'（場域模擬）':'')
      : '等待 RCS 回應';
    for (const button of document.querySelectorAll('[data-fleet-track]')) {
      button.disabled=!tasks.some(t=>button.dataset.fleetTrack.split(' ').includes(t.status));
    }
  }
  fleetConfig.forEach(cfg=>{
    if(!activeConfigs.includes(cfg)){
      const stale=$('car-'+cfg.id);if(stale)stale.hidden=true;
      const staleRoute=$('route-'+cfg.id);if(staleRoute)staleRoute.setAttribute('d','');
    }
  });
  activeConfigs.forEach((cfg,index)=>{
    const v=cars.find(v=>v.vehicle_id===cfg.id)||{vehicle_id:cfg.id,online:false};
    const card=document.createElement('article');card.className='fleet-card'+(observed===cfg.id?' selected':'');card.dataset.vehicle=cfg.id;
    const head=document.createElement('div');head.className='fleet-card-head';
    const b=document.createElement('button');b.className='fleet-pick';b.type='button';b.dataset.fleetAction='observe';b.setAttribute('aria-pressed',String(observed===cfg.id));
    const dot=document.createElement('span');dot.className='fleet-dot';dot.style.background=cfg.color;const name=document.createElement('span');name.textContent=cfg.id;b.append(dot,name);b.onclick=()=>observe(cfg.id);
    const badge=document.createElement('span');badge.className='badge'+(!v.online||v.execution_fault?' INTERRUPTED':v.paused||v.waiting_for?' QUEUED':v.active?' RUNNING':'');badge.textContent=status(v);head.append(b,badge);
    const context=role==='agv'?null:fleetTaskContext(v,tasks);
    const phase=document.createElement('p');
    phase.textContent=v.execution_fault ? v.execution_fault.phase : v.online
      ? (v.paused?'已暫停 · ':'')+(context?.historical?'最近紀錄 · ':'')+(context?.phase||v.phase||'待命')
      : '車端未連線，RCS 不會派單';
    const task=document.createElement('div');
    task.className='sub kind-inline-row';
    if(v.active){
      task.append(taskKindPill(v.active.kind,context?.jobId,v.active.charge_move),document.createTextNode(`${v.active.task_id} ｜ ${stationDisplayName(v.active.from)} → ${stationDisplayName(v.active.to)}`));
    }else{
      task.textContent='目前沒有執行中的車端任務';
    }
    const progress=document.createElement('div');progress.className='bar';const fill=document.createElement('div');fill.style.width=(v.progress||0)+'%';fill.style.background=cfg.color;progress.append(fill);
    const link=document.createElement('a');link.href=workbenchUrls[cfg.port];link.dataset.fleetAction='vehicle';link.textContent='開啟此車操作頁 ↗';
    card.append(head);
    let details;
    if (role==='rcs') {
      card.append(fleetReadings(v,true));
      details=document.createElement('details');details.className='fleet-diagnostics';
      details.open=openFleetDetails.has(cfg.id);
      const summary=document.createElement('summary');summary.dataset.fleetAction='details';summary.textContent='車況明細';
      details.append(summary);
      summary.addEventListener('click',()=>{
        if (details.open) openFleetDetails.delete(cfg.id);
        else openFleetDetails.add(cfg.id);
      });
      const profile=[v.display_name!==v.vehicle_id ? v.display_name : null,v.model].filter(Boolean);
      if (profile.length) {
        const caption=document.createElement('div');
        caption.className='fleet-profile-label';
        caption.textContent=profile.join(' · ');
        details.append(caption);
      }
      details.append(fleetReadings(v));
      const readiness = document.createElement('p');
      readiness.className='fleet-readiness';
      readiness.dataset.ready=String(v.dispatch_eligible===true);
      readiness.textContent=v.dispatch_eligible ? '可派車' : '暫不可派 · '+(v.dispatch_reason||'等待有效車況');
      card.append(readiness);
      if (ebd && v.online && v.active?.task_id) {
        const cancelBtn=document.createElement('button');
        cancelBtn.className='button';
        cancelBtn.type='button';
        cancelBtn.dataset.fleetAction='ebd-cancel';
        cancelBtn.textContent='取消 場域任務';
        cancelBtn.onclick=async()=>{
          try {
            await api('/api/cancel/'+encodeURIComponent(v.active.task_id),{});
            message('已取消 '+v.vehicle_id+' 的 場域任務。');
          }catch(error){
            message(error.message,true);
          }
          await pollOnce();
        };
        card.append(cancelBtn);
      }
      if (ebd && v.online && v.status==='FAULTED') {
        const recBtn=document.createElement('button');
        recBtn.className='button primary';
        recBtn.type='button';
        recBtn.dataset.fleetAction='ebd-recover';
        recBtn.textContent='解除故障並復歸';
        recBtn.onclick=async()=>{
          try {
            await api('/api/maps/simulation',{version:graph.version_id,revision:graph.revision,vehicle_id:v.vehicle_id,action:'recover',request_id:crypto.randomUUID()});
            message(v.vehicle_id+' 已完成故障復歸。');
          }catch(error){
            message(error.message,true);
          }
          await pollOnce();
        };
        card.append(recBtn);
      }
      if (ebd && v.online && v.status!=='MOVING' && v.loaded) {
        const clearBtn=document.createElement('button');
        clearBtn.className='button';
        clearBtn.type='button';
        clearBtn.dataset.fleetAction='ebd-clear-cargo';
        clearBtn.textContent='人工確認空車';
        clearBtn.onclick=async()=>{
          if(!window.confirm(`請確認現場已移走 ${v.vehicle_id} 車上的貨物？確認後將標記為空車並恢復可接取料單。`))return;
          try {
            await api('/api/maps/simulation',{version:graph.version_id,revision:graph.revision,vehicle_id:v.vehicle_id,action:'clear_cargo',request_id:crypto.randomUUID()});
            message(v.vehicle_id+' 已人工確認為空車。');
          }catch(error){
            message(error.message,true);
          }
          await pollOnce();
        };
        card.append(clearBtn);
      }
      if (v.dispatch_code==='RECONNECT_REVIEW' && v.reconnect_node) {
        const button=document.createElement('button');
        button.className='button';
        button.type='button';
        button.dataset.fleetAction='reconnect';
        button.textContent='核對重連位置 '+v.reconnect_node;
        button.onclick=async()=>{
          if (!window.confirm('請確認 '+v.vehicle_id+' 已在模擬點 '+v.reconnect_node+' 停妥，且沒有待核對的任務或交管保留。')) return;
          try {
            await api('/api/sim/reconnect',{vehicle_id:v.vehicle_id,confirmed_node:v.reconnect_node,confirmed:true});
            message(v.vehicle_id+' 重連已核對。');
          }catch(error){
            message(error.message,true);
          }
          await pollOnce();
        };
        card.append(button);
      }
    }
    if (context?.subtask) {
      const job=document.createElement('p');
      job.className='fleet-workflow-status';
      const parent=context.parent;
      job.textContent=parent
        ? 'WCS 搬運作業 · '+(parent.status==='COMPLETED'?'整張作業已完成':parent.wait_reason||labels[parent.status]||parent.status)
        : '所屬作業 '+context.jobId+' · 於任務追蹤查看作業結果';
      job.title=context.jobId;
      card.append(job);
    }
    card.append(phase,task,progress);
    if (role==='rcs') {
      const query=document.createElement('a');
      query.className='fleet-query-link';
      query.dataset.fleetAction='api';
      query.href='?vehicle='+encodeURIComponent(cfg.id)+'#rcs-queries';
      query.textContent='查詢回傳 ↗';
      details.append(link,query);
      card.append(details);
    } else {
      card.append(link);
    }
    nextCards.append(card);
    if(typeof render2dVehicleMarker==='function'){
      render2dVehicleMarker(cfg,index,v,graph);
    }else{
      let marker=$('car-'+cfg.id);if(!marker){marker=document.createElement('div');marker.id='car-'+cfg.id;marker.className='car fleet-car';marker.textContent='CT-0'+(index+1);marker.style.background=cfg.color;$('fleet-markers').append(marker);}
      const [mx,my]=(v.online&&Number.isFinite(v.x)&&Number.isFinite(v.y))?scenePoint(graph,v.x,v.y):[0,0];
      marker.hidden=!v.online;marker.style.left=`clamp(27px,${mx}%,calc(100% - 27px))`;marker.style.top=`clamp(20px,${my}%,calc(100% - 20px))`;marker.style.transform='translate(-50%,-50%)';marker.classList.toggle('loaded',Boolean(v.loaded)||v.phase==='搬運至目的地'||v.phase==='放料中（模擬）');marker.classList.toggle('observed',observed===cfg.id);
    }
    let route=$('route-'+cfg.id);if(!route){route=document.createElementNS('http://www.w3.org/2000/svg','path');route.id='route-'+cfg.id;route.classList.add('route','fleet-route');route.style.stroke=cfg.color;$('fleet-svg').append(route);}
    if(v.active){
      const pathNodes=v.route_path?.length>=2&&graph?v.route_path.map(id=>{const n=graph.nodes.find(x=>x.id===id);return n?scenePoint(graph,n.x,n.y):null;}).filter(Boolean):null;
      if(pathNodes&&pathNodes.length>=2){route.setAttribute('d',pathNodes.map((p,i)=>`${i?'L':'M'}${p[0]} ${p[1]}`).join(' '));}
      else{const a=coordinates[v.active.from],b=coordinates[v.active.to];route.setAttribute('d',a&&b?`M${a[0]} ${a[1]} L${b[0]} ${b[1]}`:'');}
    }else route.setAttribute('d','');
  });
  if(ebd){
    const vehSelect=$('requested-vehicle');
    const availableIds=activeConfigs.map(c=>c.id);
    for(const opt of vehSelect.options){
      const ok=opt.value===''||availableIds.includes(opt.value);
      opt.disabled=!ok;opt.hidden=!ok;
    }
    if(vehSelect.value!==''&&!availableIds.includes(vehSelect.value))vehSelect.value='';
    const selectedId=vehSelect.value;
    const car=selectedId?cars.find(v=>v.vehicle_id===selectedId):null;
    const syncKey=selectedId+':'+(car?.current_node||'');
    if(selectedId&&$('task-kind').value==='MOVE'&&car?.online&&car.current_node&&syncKey!==lastEbdSyncKey){
      lastEbdSyncKey=syncKey;
      if([...$('from').options].some(o=>o.value===car.current_node)){
        $('from').value=car.current_node;
        if($('to').value===car.current_node){
          const other=[...$('to').options].find(o=>o.value!==car.current_node);
          if(other)$('to').value=other.value;
        }
      }
    }
  }else{
    lastEbdSyncKey='';
    for(const opt of $('requested-vehicle').options){opt.disabled=false;opt.hidden=false;}
  }
  fleetCards.replaceChildren(nextCards);
  if (focusedAction) {
    (fleetCards.querySelector(`[data-vehicle="${focusedCar}"] [data-fleet-action="${focusedAction}"]`)
      ||fleetCards.querySelector(`[data-vehicle="${focusedCar}"] .fleet-pick`))?.focus({preventScroll:true});
  }
  const v=cars.find(v=>v.vehicle_id===observed);$('observe-vehicle').value=observed;
  const currentContext=role==='agv'?null:fleetTaskContext(v,tasks);
  $('vehicle-state').textContent=observed+' · '+status(v);$('vehicle-phase').textContent=v?.online?(v.paused?'車端暫停（保留進度）':(currentContext?.historical?'最近紀錄 · ':'')+(currentContext?.phase||v.phase)):'等待車端連線';$('progress-bar').style.width=(v?.progress||0)+'%';$('progress-text').textContent=(v?.progress||0)+'%';
  $('observed-detail').textContent=v?.active?`${observed} 正在執行 ${v.active.task_id}：${stationDisplayName(v.active.from)} → ${stationDisplayName(v.active.to)}；進度 ${v.progress}%。`:`${observed}：${status(v)}。`;
  document.querySelectorAll('[data-node]').forEach(n=>n.classList.toggle('target',cars.some(v=>v.active?.to===n.dataset.node)));
  const own=cars.find(v=>v.vehicle_id===ownVehicle);$('pause-toggle').textContent=own?.paused?'恢復本車模擬走行':'暫停本車模擬走行';$('pause-toggle').disabled=!own?.online;$('vehicle-cancel').disabled=!own?.active;
  $('queue-count').textContent=s.rcs?tasks.filter(t=>t.status==='QUEUED').length:'—';$('running-count').textContent=s.rcs?tasks.filter(t=>['RUNNING','DISPATCHING'].includes(t.status)).length:'—';$('complete-count').textContent=s.rcs?tasks.filter(t=>t.status==='COMPLETED').length:'—';
}
let profileEdited = false;
let profileSaving = false;
let profileSample = 0;
let faultSubmitting=false;
let readinessEdited=false,readinessSaving=false;
function renderAgvProfile(vehicle) {
  if (!vehicle?.online || vehicle.sample_at < profileSample) return;
  profileSample = vehicle.sample_at;
  $('agv-info-id').textContent = vehicle.vehicle_id;
  $('agv-info-status').textContent = '已連線 · ' + status(vehicle);
  $('agv-info-node').textContent = vehicle.current_node || vehicle.station || '路段中';
  const battVal = Number.isFinite(vehicle.battery_percent) ? vehicle.battery_percent : (Number.isFinite(vehicle.battery) ? vehicle.battery : null);
  if (battVal !== null) flowNum($('agv-info-current-battery'), battVal, { decimals: Number.isFinite(vehicle.battery_percent) ? 2 : 0, suffix: '%' });
  else $('agv-info-current-battery').textContent = '—';
  $('agv-info-distance').textContent = Number.isFinite(vehicle.distance_traveled) ?
    vehicle.distance_traveled.toFixed(2) : '—';
  $('agv-state-preview').textContent = JSON.stringify(vehicle,null,2);
  if(vehicle.readiness&&!readinessEdited&&!readinessSaving){
    $('agv-control-mode').value=vehicle.readiness.control_mode;
    $('agv-safety-state').value=vehicle.readiness.safety_state;
    $('agv-cargo-state').value=vehicle.readiness.cargo_state;
  }
  $('agv-readiness-save').disabled=readinessSaving||!!vehicle.active||!!vehicle.execution_fault||
    !!vehicle.road_edge||vehicle.pending_callbacks!==0;
  const event=vehicle.execution_fault;
  $('agv-fault-trigger').disabled=faultSubmitting||!vehicle.active||!!event;
  $('agv-fault-clear').disabled=faultSubmitting||!event||vehicle.pending_callbacks!==0;
  $('agv-fault-state').textContent=event
    ? event.phase+' · '+event.task_id+(vehicle.pending_callbacks?' · 等待 RCS 保存回報':' · 已送出，清除後仍須復歸')
    : '執行中可模擬停車與回報。';
  if (!profileEdited && !profileSaving) {
    $('agv-display-name').value = vehicle.display_name;
    $('agv-model').value = vehicle.model;
    $('agv-battery').value = vehicle.battery;
  }
  $('agv-profile-save').disabled = profileSaving;
}
if (role==='agv') {
  $('agv-readiness-form').onchange=()=>{readinessEdited=true;};
  $('agv-readiness-form').onsubmit=async event=>{
    event.preventDefault();
    if(readinessSaving)return;
    const fields=['agv-control-mode','agv-safety-state','agv-cargo-state'].map($);
    const [control_mode,safety_state,cargo_state]=fields.map(field=>field.value);
    readinessSaving=true;
    $('agv-readiness-save').disabled=true;
    fields.forEach(field=>field.disabled=true);
    const feedback=$('agv-readiness-result');
    try{
      await api('/api/sim/readiness',{control_mode,safety_state,cargo_state});
      readinessEdited=false;
      feedback.textContent='已儲存，RCS 會按更新後的車況重新判定。';
    }catch(e){feedback.textContent=e.message;}
    finally{
      readinessSaving=false;
      fields.forEach(field=>field.disabled=false);
      await pollOnce();
    }
  };
  const submitFault=async action=>{
    const vehicle=snapshot?.vehicle;
    const taskId=action==='TRIGGER'?vehicle?.active?.task_id:vehicle?.execution_fault?.task_id;
    if(!taskId||faultSubmitting)return;
    faultSubmitting=true;
    renderAgvProfile(vehicle);
    try{
      const request=action==='TRIGGER'?{action,task_id:taskId,code:$('agv-fault-code').value}:{action,task_id:taskId};
      await api('/api/sim/fault',request);
      $('agv-fault-result').textContent=action==='TRIGGER'?'已停止模擬車，故障回報已排入佇列。':'故障訊號已清除，請到 RCS 或 WCS 完成人工核對與復歸。';
    }catch(e){$('agv-fault-result').textContent=e.message;}
    finally{faultSubmitting=false;await pollOnce();}
  };
  $('agv-fault-trigger').onclick=()=>submitFault('TRIGGER');
  $('agv-fault-clear').onclick=()=>submitFault('CLEAR');
  $('agv-traffic-link').href = 'http://127.0.0.1:8211/?vehicle=' + encodeURIComponent(ownVehicle) + '#rcs-queries';
  $('agv-profile-form').addEventListener('input',()=>{profileEdited=true;});
  $('agv-profile-form').onsubmit=async event=>{
    event.preventDefault();
    if (profileSaving) return;
    profileSaving=true;
    const fields=['agv-battery','agv-display-name','agv-model'].map($);
    fields.forEach(field=>field.readOnly=true);
    $('agv-profile-save').disabled=true;
    const feedback=$('agv-profile-feedback');
    try {
      const vehicle=await api('/api/sim/profile',{
        battery:Number($('agv-battery').value),
        display_name:$('agv-display-name').value.trim(),
        model:$('agv-model').value.trim()
      });
      profileSaving=false;
      profileEdited=false;
      renderAgvProfile(vehicle);
      feedback.textContent='已套用，車端 GET /api/state 現在回傳電量 '+vehicle.battery+'%。';
    } catch (error) {
      feedback.textContent='未套用：'+error.message;
    } finally {
      profileSaving=false;
      fields.forEach(field=>field.readOnly=false);
      $('agv-profile-save').disabled=false;
    }
  };
}
const chargeFields={'charge-general':'general_below','charge-forced':'forced_below','charge-target':'target'};
let chargeEdited=false,chargeSaving=false;
function renderCharging(rcs){
  if(role!=='rcs'||!rcs?.charging)return;
  const {policy,cycles}=rcs.charging;
  if(!chargeEdited&&!chargeSaving)
    for(const [id,key] of Object.entries(chargeFields))$(id).value=policy[key];
  const occupancy=rcs.stations?.stations||[];
  const graph=rcs.roads?.graph;
  if(graph?.units==='mm'){
    const chargers=graph.nodes.filter(n=>n.kind==='station'&&n.category==='charging');
    if(!chargers.length){
      $('charge-stations').textContent='目前地圖未設定充電站';
      return;
    }
    const vehicles=snapshot?.vehicles||[];
    $('charge-stations').textContent=chargers.map(n=>{
      const tag=n.id;
      const title=(n.code||('Tag '+tag))+' (Tag '+tag+')';
      const cycle=cycles.find(c=>c.station===tag||c.station===n.code);
      if(cycle)return title+' · '+cycle.vehicle_id+' · '+({TO_CHARGER:'前往',CHARGING:'充電',LEAVING:'等待離站',REVIEW:'待核對'})[cycle.stage];
      const chargingCar=vehicles.find(v=>v.online&&(v.current_node===tag||v.station===tag)&&v.charging?.active);
      if(chargingCar)return title+' · '+chargingCar.vehicle_id+' 充電中';
      const occupant=occupancy.find(s=>s.node===tag)?.occupants?.[0]||vehicles.find(v=>v.current_node===tag||v.station===tag);
      return title+' · '+(occupant?occupant.vehicle_id+' 占用':'空閒');
    }).join(' ／ ');
    return;
  }
  $('charge-stations').textContent=['CHG1','CHG2'].map(station=>{
    const cycle=cycles.find(c=>c.station===station);
    if(cycle)return station+' · '+cycle.vehicle_id+' · '+({TO_CHARGER:'前往',CHARGING:'充電',LEAVING:'等待離站',REVIEW:'待核對'})[cycle.stage];
    const occupant=occupancy.find(s=>s.node===station)?.occupants[0];
    return station+' · '+(occupant?occupant.vehicle_id+' 占用':'空閒');
  }).join(' ／ ');
}
if(role==='rcs'){
  const form=$('charging-policy');
  form.oninput=()=>{chargeEdited=true;};
  form.onsubmit=async event=>{
    event.preventDefault();
    if(chargeSaving)return;
    chargeSaving=true;
    $('charge-save').disabled=true;
    try{
      const body=Object.fromEntries(Object.entries(chargeFields).map(([id,key])=>[key,Number($(id).value)]));
      await api('/api/charging/policy',body);
      chargeEdited=false;
      $('charge-feedback').textContent='已儲存。已預約的回充保留原有目標。';
      showToast('回充設定已儲存。');
    }catch(e){$('charge-feedback').textContent=e.message;showToast(e.message,true);}
    finally{chargeSaving=false;$('charge-save').disabled=false;await pollOnce();}
  };
}

function render(s){
  if(role==='agv') renderAgvProfile(s.vehicle);

  snapshot=s;syncFleetConfigFromSnapshot(s);document.dispatchEvent(new CustomEvent('rcs-snapshot',{detail:s}));const r=s.rcs;
  renderCharging(r);
  light('rcs-light',!!r,role==='agv'?'本車獨立操作頁':r?'RCS 已連線':'RCS 未連線');const warnings=[];
  if(s.rcs_error)warnings.push('RCS 未連線：'+s.rcs_error);if(r?.storage_error)warnings.push('任務儲存異常：'+r.storage_error);
  (s.vehicles||[]).forEach(v=>{if(!v.online)warnings.push(v.vehicle_id+' 離線：'+v.error);if(v.callback_error)warnings.push(v.vehicle_id+' 回報待補送：'+v.callback_error);});
  $('global-error').hidden=!warnings.length;$('global-error').textContent=warnings.join('；');renderRoads(s);renderFleet(s);renderVehiclesPanel(s);renderStations(s);renderConsole(s);renderFactoryIso(s);
  if(r){
    const ebdActive=r.roads?.graph?.units==='mm';
    if(ebdActive!==lastEbdMode){lastEbdMode=ebdActive;updateTaskKind();}
    else if(typeof updateOrderSummary==='function')updateOrderSummary();
    $('dispatch-mode').textContent=r.auto_dispatch?'自動派車已開啟':'自動派車已暫停';
    $('dispatch-toggle').textContent=r.auto_dispatch?'暫停新任務派發':'開啟自動派車';
    const spdBox=$('sim-speed-switch');
    if(spdBox){
      spdBox.hidden=!ebdActive||role!=='rcs';
      if(ebdActive&&Number.isFinite(r.sim_speed)){
        spdBox.querySelectorAll('button').forEach(b=>b.setAttribute('aria-pressed',String(b.textContent===r.sim_speed+'×')));
      }
    }
    const dlBanner=$('deadlock-banner');
    if(dlBanner){
      const dls=r.deadlocks||[];
      dlBanner.hidden=!dls.length;
      if(dls.length){
        $('deadlock-text').textContent=`偵測到 ${dls.length} 筆互鎖／長時等待任務：`+dls.map(d=>`${d.vehicle_id||''} ${d.task_id}（已等 ${d.waiting_sec}s）`).join('、');
      }
    }
  }
  const rcsTasks=r?.tasks||[];
  const rawWcsJobs=(typeof workflowSnapshot!=='undefined'&&Array.isArray(workflowSnapshot?.jobs)?workflowSnapshot.jobs:[]);
  const histChildrenByJob=new Map();
  const histAttachedTaskIds=new Set();
  for(const j of rawWcsJobs){
    const kids=rcsTasks.filter(t=>t.job_id===j.id||(Array.isArray(j.task_ids)&&j.task_ids.includes(t.id)))
      .sort((a,b)=>(a.created_at||0)-(b.created_at||0));
    if(kids.length){
      histChildrenByJob.set(j.id,kids);
      kids.forEach(k=>histAttachedTaskIds.add(k.id));
    }
  }
  const wcsJobs=rawWcsJobs
    .filter(j=>!rcsTasks.some(t=>t.id===j.id))
    .map(j=>{
      const stepName=(typeof workflowSteps!=='undefined'&&workflowSteps[j.step])||j.step||'';
      const stepOrder=['WAIT_SOURCE','RESERVE','TO_SOURCE','PICK','WAIT_DEST','TO_DEST','DROP','RELEASE','DONE'];
      const stepIdx=Math.max(0,stepOrder.indexOf(j.step));
      const pct=j.status==='COMPLETED'?100:Math.round((stepIdx/(stepOrder.length-1))*100);
      return {
        _isWcs:true,
        _children:histChildrenByJob.get(j.id)||[],
        id:j.id,
        kind:'TRANSPORT',
        job_id:null,
        charge_move:false,
        from:j.from,
        to:j.to,
        assigned_vehicle:j.vehicle_id||null,
        status:j.status==='WAITING'?'QUEUED':j.status,
        raw_wcs_status:j.status,
        progress:pct,
        phase:'WCS 整張搬運 · '+stepName,
        wait_reason:j.wait_reason||null,
        wait_since:j.wait_started_at||j.updated_at,
        note:j.cancel_reason||'',
        created_at:j.created_at||0,
        timing:{completed_at:j.status==='COMPLETED'?j.updated_at:null},
        cancel_requested_at:j.cancel_requested_at||null,
      };
    });
  const topRcsTasks=rcsTasks.filter(t=>!histAttachedTaskIds.has(t.id));
  const tasks=[...topRcsTasks,...wcsJobs].sort((a,b)=>(a.created_at||0)-(b.created_at||0));
  $('tasks').replaceChildren();
  const dateVal=$('history-date')?.value||'';
  const queryVal=($('history-search')?.value||'').trim().toLowerCase();
  const scopedTasks=tasks.filter(t=>{
    if(dateVal&&labTime(t.created_at).slice(0,10)!==dateVal)return false;
    if(queryVal){
      const hay=[t.id,t.from,t.to,stationDisplayName(t.from),stationDisplayName(t.to),t.assigned_vehicle,t.status,t.phase,t.note].join(' ').toLowerCase();
      if(!hay.includes(queryVal))return false;
    }
    return true;
  });
  const completedTasks=scopedTasks.filter(t=>t.status==='COMPLETED');
  const durations=completedTasks.map(t=>(t.timing?.completed_at&&t.created_at)?(t.timing.completed_at-t.created_at)/1000:null).filter(v=>Number.isFinite(v)&&v>=0);
  if($('kpi-done'))flowNum($('kpi-done'),completedTasks.length,{decimals:0});
  if($('kpi-avg-sec')){
    if(durations.length)flowNum($('kpi-avg-sec'),durations.reduce((a,b)=>a+b,0)/durations.length,{decimals:1,suffix:'s'});
    else $('kpi-avg-sec').textContent='—';
  }
  if($('kpi-yields'))flowNum($('kpi-yields'),scopedTasks.filter(t=>t.kind==='YIELD').length,{decimals:0});
  if($('kpi-charges'))flowNum($('kpi-charges'),scopedTasks.filter(t=>t.charge_move).length,{decimals:0});
  const isProblem=t=>['CANCELED','FAILED','INTERRUPTED'].includes(t.status);
  const isActive=t=>['QUEUED','DISPATCHING','RUNNING'].includes(t.status);
  const counts={
    all:scopedTasks.length,
    active:scopedTasks.filter(isActive).length,
    completed:scopedTasks.filter(t=>t.status==='COMPLETED').length,
    problem:scopedTasks.filter(isProblem).length,
  };
  document.querySelectorAll('[data-history-filter]').forEach(btn=>{
    const key=btn.dataset.historyFilter;
    const base=({all:'全部',active:'進行中／等待',completed:'已完成',problem:'取消／異常'})[key]||key;
    btn.textContent=`${base} (${counts[key]??0})`;
    btn.setAttribute('aria-pressed',String(historyFilter===key));
  });
  const filteredTasks=scopedTasks.filter(t=>
    historyFilter==='all'?true:historyFilter==='active'?isActive(t):historyFilter==='completed'?t.status==='COMPLETED':isProblem(t)
  );
  const hasDetailFilter=Boolean(dateVal||queryVal);
  const matchCountEl=$('history-match-count');
  if(matchCountEl)matchCountEl.textContent=hasDetailFilter?`符合 ${filteredTasks.length} / ${tasks.length} 筆`:`共 ${filteredTasks.length} 筆`;
  const rowLimit=hasDetailFilter?500:50;
  [...filteredTasks].reverse().slice(0,rowLimit).forEach(t=>{
    const tr=document.createElement('tr');const id=document.createElement('td');id.textContent=t.id;if(t.priority==='URGENT'){const ub=document.createElement('span');ub.className='badge urgent';ub.textContent='急單';id.append(ub);}const when=document.createElement('small');when.textContent=labTime(t.created_at);id.append(when);const kindRow=document.createElement('div');kindRow.className='kind-inline-row';kindRow.append(taskKindPill(t.kind,t.job_id,t.charge_move));if(t.kind==='YIELD'&&t.parent_task){const pm=document.createElement('small');pm.textContent='原任務 '+t.parent_task;kindRow.append(pm);}else if(t.kind==='MOVE'&&t.job_id){const jm=document.createElement('small');jm.textContent=t.job_id;kindRow.append(jm);}id.append(kindRow);
    const route=document.createElement('td');route.textContent=stationDisplayName(t.from)+' → '+stationDisplayName(t.to);
    const car=document.createElement('td');car.textContent=t.assigned_vehicle||'尚未指派／舊版未記錄';
    const state=document.createElement('td');const badge=document.createElement('span');badge.className='badge '+t.status;badge.textContent=labels[t.status]||t.status;const phase=document.createElement('small');phase.textContent=(t.wait_reason||(t.kind==='MOVE'&&t.job_id&&t.status==='COMPLETED'?'作業移動子任務到站':t.phase))+' · '+t.progress+'%';state.append(badge,phase);if(t.note){const n=document.createElement('small');n.textContent=t.note;state.append(n);}
    const action=document.createElement('td');const actRow=document.createElement('div');actRow.className='kind-inline-row';const trk=document.createElement('button');trk.className='button';trk.type='button';trk.style.cssText='padding:3px 8px;min-height:26px;font-size:11.5px';trk.textContent='追蹤';trk.onclick=()=>{if(t._isWcs){if(typeof trackWorkflow==='function')trackWorkflow(t.id);}else if(typeof trackTask==='function'){trackTask(t.id);}if(typeof setView==='function')setView('tracking',true);};actRow.append(trk);if(['QUEUED','RUNNING','DISPATCHING'].includes(t.status)&&!(t._isWcs&&t.cancel_requested_at)){const b=document.createElement('button');b.className='cancel';b.type='button';b.textContent='取消';b.disabled=t.status==='DISPATCHING';b.onclick=async()=>{b.disabled=true;try{if(t._isWcs){await api('/api/jobs/'+encodeURIComponent(t.id)+'/cancel',{reason:'操作員從歷史與日誌取消整張作業'});message('已送出 WCS 作業取消：'+t.id);if(typeof refreshWorkflow==='function')await refreshWorkflow();}else{await api('/api/cancel/'+encodeURIComponent(t.id),{});message('已送出取消：'+t.id);}}catch(e){message(e.message,true);}await pollOnce();};actRow.append(b);}action.append(actRow);
    if(t.wait_reason){const w=document.createElement('small');w.textContent='開始等待：'+labTime(t.wait_since);state.append(w);}tr.append(id,route,car,state,action);$('tasks').append(tr);
    if(t._isWcs&&Array.isArray(t._children)&&t._children.length){
      t._children.forEach((child,idx)=>{
        const ctr=document.createElement('tr');ctr.className='history-subtask-row';
        const cid=document.createElement('td');
        const leg=idx===0?'取料移動':idx===1?'放料移動':'移動 #'+(idx+1);
        cid.innerHTML='';
        const cTitle=document.createElement('div');cTitle.className='kind-inline-row';
        const arrow=document.createElement('span');arrow.className='subtask-branch';arrow.textContent='↳ '+leg;
        const cCode=document.createElement('small');cCode.textContent=child.id;
        cTitle.append(arrow,cCode);
        const cWhen=document.createElement('small');cWhen.textContent=labTime(child.created_at);
        cid.append(cTitle,cWhen);
        const croute=document.createElement('td');croute.textContent=stationDisplayName(child.from)+' → '+stationDisplayName(child.to);
        const ccar=document.createElement('td');ccar.textContent=child.assigned_vehicle||'—';
        const cstate=document.createElement('td');
        const cbadge=document.createElement('span');cbadge.className='badge '+child.status;cbadge.textContent=labels[child.status]||child.status;
        const cphase=document.createElement('small');cphase.textContent=(child.status==='COMPLETED'?'作業移動子任務到站':child.phase)+' · '+child.progress+'%';
        cstate.append(cbadge,cphase);
        const cact=document.createElement('td');
        const ctrk=document.createElement('button');ctrk.className='button';ctrk.type='button';ctrk.style.cssText='padding:2px 7px;min-height:24px;font-size:11px';ctrk.textContent='子任務明細';
        ctrk.onclick=()=>{if(typeof trackWorkflow==='function')trackWorkflow(t.id);if(typeof trackTask==='function')trackTask(child.id);if(typeof setView==='function')setView('tracking',true);};
        cact.append(ctrk);
        ctr.append(cid,croute,ccar,cstate,cact);
        $('tasks').append(ctr);
      });
    }
  });
  if(!filteredTasks.length){const tr=document.createElement('tr');const td=document.createElement('td');td.colSpan=5;td.className='empty';td.textContent=r?(tasks.length?'此篩選條件下沒有符合的任務。':'目前沒有任務。先從介接服務建立搬運單。'):'RCS 離線，暫無法讀取任務。';tr.append(td);$('tasks').append(tr);}
  renderEventsPanel(r?.events||[]);
}
let archivedEventsCache=null,archivedEventsKey='';
function renderEventRows(list,emptyMsg){
  $('events').replaceChildren();
  list.forEach(e=>{
    const row=document.createElement('div');row.className='event';
    const text=document.createElement('b');text.textContent=e.message||'';
    const meta=document.createElement('small');
    const tag=e.task_id||e.station||'SYSTEM';
    meta.textContent=labTime(e.at)+' · '+tag+(e.vehicle_id?' · '+e.vehicle_id:'');
    row.append(text,meta);$('events').append(row);
  });
  if(!list.length){const row=document.createElement('div');row.className='empty';row.textContent=emptyMsg;$('events').append(row);}
}
function renderEventsPanel(liveEvents){
  const dateVal=$('events-date')?.value||'';
  const svcVal=$('events-service')?.value||'rcs';
  const qVal=($('events-search')?.value||'').trim().toLowerCase();
  const modeEl=$('events-mode-label');
  const cntEl=$('events-match-count');
  if(dateVal||svcVal==='ecs'){
    const useDate=dateVal||labTime(Date.now()).slice(0,10);
    if(modeEl)modeEl.textContent=`歷史日誌（${svcVal.toUpperCase()} · ${useDate}）`;
    const reqKey=svcVal+'|'+useDate+'|'+qVal;
    if(reqKey===archivedEventsKey&&archivedEventsCache){
      if(cntEl)cntEl.textContent=`共 ${archivedEventsCache.total} 筆`;
      renderEventRows(archivedEventsCache.entries,'該日期與條件下沒有日誌紀錄。');
    }else{
      archivedEventsKey=reqKey;
      fetch(`/api/logs?service=${encodeURIComponent(svcVal)}&date=${encodeURIComponent(useDate)}&q=${encodeURIComponent(qVal)}&limit=300`)
        .then(res=>res.json())
        .then(data=>{
          if(reqKey!==archivedEventsKey)return;
          archivedEventsCache=data;
          if(cntEl)cntEl.textContent=`共 ${data.total||0} 筆`;
          renderEventRows(data.entries||[],'該日期與條件下沒有日誌紀錄。');
        })
        .catch(()=>{
          if(reqKey!==archivedEventsKey)return;
          renderEventRows([],'無法讀取歷史日誌 API。');
        });
    }
    return;
  }
  archivedEventsCache=null;archivedEventsKey='';
  if(modeEl)modeEl.textContent='即時事件（RCS 最新 150 筆）';
  const filtered=qVal?liveEvents.filter(e=>[e.task_id,e.vehicle_id,e.message].join(' ').toLowerCase().includes(qVal)):liveEvents;
  if(cntEl)cntEl.textContent=qVal?`符合 ${filtered.length} / ${liveEvents.length} 筆`:`顯示 ${Math.min(filtered.length,50)} / ${liveEvents.length} 筆`;
  renderEventRows(filtered.slice(0,qVal?150:50),qVal?'沒有符合關鍵字的事件。':'等待第一張任務與車端回報。');
}
async function pollOnce(){try{render(await api('/api/snapshot'));}catch(e){$('global-error').hidden=false;$('global-error').textContent='本頁服務連線失敗：'+e.message;showFactoryMapVersion(null);renderFactoryIso(null);}}
async function poll(){
  await pollOnce();
  const fast=snapshot?.vehicles?.some(v=>(v.mode==='MAP_SIMULATION'||v.mode==='EBD_SIMULATION')&&v.status==='MOVING');
  setTimeout(poll,fast?250:850);
}
function busyControls(value){busy=value;$('submit').disabled=value;$('demo-batch').disabled=value;const r=$('ebd-reset');if(r)r.disabled=value;}
let submitCooldownUntil=0,confirmPendingKey='',confirmTimer=0;
function findActiveDuplicateTask(){
  const tasks=snapshot?.rcs?.tasks||[];
  const ebd=isEbdMap();
  const isTransport=$('task-kind')?.value==='WORKFLOW';
  const kind=ebd?(isTransport?'TRANSPORT':'MOVE'):(isTransport?'TRANSPORT':'MOVE');
  const from=$('from')?.value||'';
  const to=$('to')?.value||'';
  const vid=$('requested-vehicle')?.value||'';
  return tasks.find(t=>{
    if(!['QUEUED','RUNNING','DISPATCHING'].includes(t.status))return false;
    if(t.to!==to)return false;
    if(ebd){
      if(t.kind!==kind)return false;
      if(isTransport&&t.from!==from)return false;
    }else{
      if(t.from!==from)return false;
    }
    if(vid&&(t.assigned_vehicle||t.requested_vehicle)&&(t.assigned_vehicle!==vid&&t.requested_vehicle!==vid))return false;
    return true;
  })||null;
}
function resetOrderConfirm(){
  if(confirmTimer){clearTimeout(confirmTimer);confirmTimer=0;}
  const wasPending=Boolean(confirmPendingKey);
  confirmPendingKey='';
  const btn=$('submit');
  if(btn)btn.classList.remove('confirm-ready','confirm-warn');
  if(wasPending&&!busy)updateTaskKind();
  updateOrderSummary();
}
document.addEventListener('keydown',e=>{if(e.key==='Escape'&&confirmPendingKey)resetOrderConfirm();});
$('task-form').onsubmit=async e=>{
  e.preventDefault();if(busy)return;
  const ebd=isEbdMap();
  const isTransport=$('task-kind').value==='WORKFLOW';
  if(!ebd&&$('from').value===$('to').value){message('請選擇不同的起點與終點。',true);return;}
  if(ebd&&!$('to').value){message('請選擇目的地站點。',true);return;}
  if(ebd&&isTransport&&$('from').value===$('to').value){message('請選擇不同的取料站與放料站。',true);return;}
  const nowTs=Date.now();
  if(nowTs<submitCooldownUntil){message('請稍候，避免重複送出同一筆指令。',true);return;}
  const vid=$('requested-vehicle').value||null;
  const priority=$('task-priority')?.value||'NORMAL';
  const formKey=[ebd?'ebd':'std',isTransport?'T':'M',$('from').value,$('to').value,vid||'',priority].join('|');
  if(confirmPendingKey!==formKey){
    if(confirmTimer){clearTimeout(confirmTimer);confirmTimer=0;}
    confirmPendingKey=formKey;
    const dup=findActiveDuplicateTask();
    const sum=$('order-summary');
    const btn=$('submit');
    if(sum){
      sum.classList.toggle('warn',Boolean(dup));
      sum.classList.toggle('confirming',!dup);
      const baseText=sum.dataset.baseSummary||sum.textContent;
      sum.textContent=dup
        ? baseText+' ｜ ⚠️ 偵測到相同任務「'+dup.id+'（'+(labels[dup.status]||dup.status)+'）」，再點一次按鈕仍會建立新單（6 秒後自動取消確認）'
        : baseText+' ｜ 請核對摘要後再點一次「確認送出」（6 秒後自動取消）';
    }
    if(btn){
      btn.textContent=dup?'確認仍要重複派發 →':'確認送出 →';
      btn.classList.add('confirm-ready');
      btn.classList.toggle('confirm-warn',Boolean(dup));
    }
    confirmTimer=setTimeout(resetOrderConfirm,6000);
    return;
  }
  resetOrderConfirm();
  submitCooldownUntil=nowTs+1500;
  $('submit').textContent='派發中…';
  busyControls(true);if(!requestId)requestId=crypto.randomUUID();
  try{
    if(ebd&&!isTransport){
      const graph=snapshot.rcs.roads.graph;
      const v=role==='rcs'
        ? await api('/api/maps/simulation',{version:graph.version_id,revision:graph.revision,vehicle_id:vid,priority,action:'move',request_id:requestId,target:$('to').value})
        : await api('/api/maps/move',{version:graph.version_id,vehicle_id:vid,priority,request_id:requestId,kind:'MOVE',from:$('from').value,to:$('to').value});
      const assigned=v.simulation?.vehicle_id||v.vehicle_id||vid||'AGV';
      const routeText=v.simulation?.path?.join(' → ')||'';
      const prefix=vid?('已派發 '+assigned):('RCS 自動指派 '+assigned);
      message(v.queued
        ? (prefix+' 已排入等待：'+(v.wait_reason||'等待阻擋車輛自動讓位'))
        : prefix+' 前往 '+stationDisplayName($('to').value)+(routeText?'（'+routeText+'）':''));
      $('last-created').hidden=false;$('last-created').textContent='場域移動（'+assigned+'）：'+(v.task_id||v.simulation?.id||requestId);
      $('order-tracking').hidden=!v.task_id;
      if(v.task_id)trackTask(v.task_id);
      setComposer(false);
      requestId=null;
    }else{
      const workflow=$('task-kind').value==='WORKFLOW';
      const v=await api(workflow?'/api/jobs':'/api/tasks',{request_id:requestId,kind:workflow?undefined:'MOVE',priority,from:$('from').value,to:$('to').value,requested_vehicle:vid});
      const item=workflow?v.job:v.task;
      message((v.duplicate?'找到同一張：':workflow?'WCS 已建立整張搬運作業（由 WCS 驅動 RCS 與 ECS）：':'RCS 已建立移動任務：')+item.id);
      $('last-created').hidden=false;$('order-tracking').hidden=false;$('last-created').textContent='最近建立：'+item.id;
      if(workflow){setComposer(false);trackWorkflow(item.id);}else trackTask(item.id);
      requestId=null;
    }
  }catch(e){message(e.message+(ebd?'':'；可再次送出，同一請求不會重複建立。'),true);}
  finally{busyControls(false);updateTaskKind();await pollOnce();}
};
function currentVehicleNodeText(vid){
  if(!vid||!snapshot)return null;
  const v=snapshot.vehicles?.find(x=>x.vehicle_id===vid);
  const node=v?.current_node||v?.station;
  if(!node)return '行駛路段中';
  return typeof stationDisplayName==='function'?stationDisplayName(node):('Tag '+node);
}
function updateOrderSummary(){
  const ebd=isEbdMap();
  const move=$('task-kind').value==='MOVE';
  const vid=$('requested-vehicle')?.value||'';
  const prio=$('task-priority')?.value==='URGENT'?'急單':'一般';
  const toLabel=$('to')?.selectedOptions[0]?.textContent||$('to')?.value||'—';
  const fromLabel=$('from')?.selectedOptions[0]?.textContent||$('from')?.value||'—';
  const liveBox=$('move-origin-live');
  if(liveBox){
    if(ebd&&move){
      liveBox.hidden=false;
      $('from').hidden=true;
      if($('swap-stations'))$('swap-stations').hidden=true;
      if(vid){
        const curPos=currentVehicleNodeText(vid)||'讀取中';
        liveBox.textContent='實際起點：'+curPos+'（'+vid+' 當前位置，隨車況同步）';
      }else{
        liveBox.textContent='實際起點：由 RCS 依自動派中車輛的當前位置出發';
      }
    }else{
      liveBox.hidden=true;
      $('from').hidden=false;
      if($('swap-stations'))$('swap-stations').hidden=false;
    }
  }
  const sum=$('order-summary');
  if(!sum)return;
  const kindTxt=move?'點到點移動':'搬運';
  const carTxt=vid||'RCS 自動選車';
  const originTxt=(ebd&&move)?(vid?(currentVehicleNodeText(vid)||'當前位置'):'派中車當前位置'):fromLabel;
  const baseSummary='即將派發：【'+kindTxt+'・'+prio+'】'+carTxt+' ｜ '+originTxt+' → '+toLabel;
  sum.dataset.baseSummary=baseSummary;
  if(confirmPendingKey)return;
  const dup=findActiveDuplicateTask();
  sum.classList.remove('confirming');
  sum.classList.toggle('warn',Boolean(dup));
  sum.textContent=dup?(baseSummary+' ｜ ⚠️ 已有相同任務執行／排隊中（'+dup.id+'）'):baseSummary;
}
const ebdResetBtn=$('ebd-reset');
if(ebdResetBtn){
  ebdResetBtn.onclick=async()=>{
    if(busy||!isEbdMap())return;
    const graph=snapshot.rcs.roads.graph;
    const vid=$('requested-vehicle').value||null;
    busyControls(true);
    try{
      await api('/api/maps/simulation',{version:graph.version_id,revision:graph.revision,vehicle_id:vid,action:'reset',request_id:crypto.randomUUID()});
      message(vid?(vid+' 已回到模擬起點。'):'所有 模擬車已回到模擬起點。');
    }catch(e){message(e.message,true);}
    finally{busyControls(false);await pollOnce();}
  };
}
for(const id of ['from','to','requested-vehicle','task-priority','task-kind']){
  if($(id))$(id).addEventListener('change',()=>{
    requestId=null;
    if(confirmPendingKey)resetOrderConfirm();
    if(id==='requested-vehicle'&&isEbdMap()){lastEbdSyncKey='';if(snapshot)renderFleet(snapshot);}
    updateOrderSummary();
  });
}
$('demo-batch').onclick=async()=>{if(busy)return;busyControls(true);let count=0;try{for(const [from,to] of [['A','B'],['B','WIP'],['C','A'],['HOME','C']]){await api('/api/tasks',{request_id:crypto.randomUUID(),from,to});count++;}message('已建立 4 張測試任務。最多三車併行；點位被占用或預留時會等待，請查看點位區。');}catch(e){message('已建立 '+count+' 張；後續失敗：'+e.message,true);}finally{busyControls(false);await pollOnce();}};
$('dispatch-toggle').onclick=async()=>{try{await api('/api/dispatch',{enabled:!snapshot?.rcs?.auto_dispatch});message('派車設定已更新。');}catch(e){message(e.message,true);}await pollOnce();};
$('pause-toggle').onclick=async()=>{const own=snapshot?.vehicles?.find(v=>v.vehicle_id===ownVehicle);try{await api('/api/control',{paused:!own?.paused});message(ownVehicle+' 的暫停設定已更新。');}catch(e){message(e.message,true);}await pollOnce();};
$('vehicle-cancel').onclick=async()=>{const id=snapshot?.vehicles?.find(v=>v.vehicle_id===ownVehicle)?.active?.task_id;if(!id)return;try{await api('/api/cancel/'+encodeURIComponent(id),{});message(ownVehicle+' 的目前任務已取消。');}catch(e){message(e.message,true);}await pollOnce();};
if(role==='agv'){
  [...$('observe-vehicle').options].forEach(o=>{if(o.value!==ownVehicle)o.remove();});
  const sw=$('agv-debug-switcher');
  if(sw){
    sw.replaceChildren();
    fleetConfig.forEach(c=>{
      const a=document.createElement('a');
      a.href=workbenchUrls[c.port]+'/';
      a.textContent=c.id+' (:'+c.port+')';
      if(c.id===ownVehicle)a.className='current';
      sw.append(a);
    });
    const back=document.createElement('a');
    back.href=workbenchUrls[8211]+'/#vehicles';
    back.textContent='← RCS 車輛管理';
    sw.append(back);
  }
}
let vmFilter='all';
document.querySelectorAll('[data-vm-filter]').forEach(btn=>{
  btn.onclick=()=>{
    vmFilter=btn.dataset.vmFilter||'all';
    document.querySelectorAll('[data-vm-filter]').forEach(b=>b.setAttribute('aria-pressed',String(b===btn)));
    if(snapshot)renderVehiclesPanel(snapshot);
  };
});
async function runVehicleSimAction(vid,actionPayload,okMsg){
  const g=snapshot?.rcs?.roads?.graph;
  if(!g||g.units!=='mm'){showToast('請於場域地圖模式或獨立模擬頁操作此項。',true);return;}
  try{
    await api('/api/maps/simulation',{version:g.version_id,revision:g.revision,vehicle_id:vid,request_id:crypto.randomUUID(),...actionPayload});
    showToast(okMsg);
    await pollOnce();
  }catch(e){showToast(e.message,true);}
}
function isSimulatedVehicle(v){
  const fm=String(v?.fleet_mode||'').toUpperCase();
  if(fm==='REAL')return false;
  if(fm==='SIM')return true;
  const m=String(v?.mode||'').toUpperCase();
  return !m||m.includes('SIM');
}
async function saveFleetConfigList(nextVehicles){
  const res=await api('/api/fleet/config',{vehicles:nextVehicles});
  showToast(res.message||'車隊設定已儲存至 data/fleet.json');
  const banner=$('vm-restart-banner');
  if(banner){
    if(res.requires_restart){
      banner.hidden=false;
      banner.textContent='⚠️ '+res.message;
    }else{
      banner.hidden=true;
    }
  }
  await pollOnce();
  return res;
}
function nextFreeSimPort(list){
  const used=new Set([8210,8211,8215,8216,...list.filter(v=>!v.host||v.host==='127.0.0.1'||v.host==='localhost').map(v=>Number(v.port))]);
  let p=8212;
  while(used.has(p))p++;
  return p;
}
function nextSimVehicleId(list){
  const used=new Set(list.map(v=>v.vehicle_id.toUpperCase()));
  for(let i=1;i<=99;i++){
    const cand='CT-SIM-'+String(i).padStart(2,'0');
    if(!used.has(cand))return cand;
  }
  return 'CT-SIM-'+Date.now().toString().slice(-3);
}
const FC_PALETTE=['#266549','#326b95','#865a1e','#7c3aed','#0f766e','#be123c','#1d4ed8','#b45309'];
let fcEditingId=null;
function openFleetConfigDialog(editId=null){
  const dlg=$('fleet-config-dialog');
  if(!dlg||role!=='rcs')return;
  fcEditingId=editId;
  const currentList=fleetConfigRaw.length?fleetConfigRaw:fleetConfig.map(c=>({vehicle_id:c.id,mode:c.mode||'SIM',host:c.host||'127.0.0.1',port:c.port||8212,color:c.color||'#266549',enabled:c.enabled!==false}));
  const existing=editId?currentList.find(v=>v.vehicle_id===editId):null;
  $('fc-dialog-title').textContent=existing?('編輯車輛設定：'+existing.vehicle_id):'新增車輛（寫入 data/fleet.json）';
  $('fc-id').value=existing?existing.vehicle_id:nextSimVehicleId(currentList);
  $('fc-id').readOnly=Boolean(existing);
  $('fc-mode').value=existing?(existing.mode||'SIM'):'SIM';
  $('fc-host').value=existing?(existing.host||'127.0.0.1'):'127.0.0.1';
  $('fc-port').value=existing?existing.port:nextFreeSimPort(currentList);
  const col=existing?(existing.color||'#266549'):FC_PALETTE[currentList.length%FC_PALETTE.length];
  $('fc-color').value=col;
  if($('fc-color-hex'))$('fc-color-hex').textContent=col;
  $('fc-enabled').checked=existing?(existing.enabled!==false):true;
  $('fc-error').textContent='';
  $('fc-delete').hidden=!existing||currentList.length<=1;
  dlg.showModal();
}
if($('vm-add-btn'))$('vm-add-btn').onclick=()=>openFleetConfigDialog(null);
if($('fc-dialog-close'))$('fc-dialog-close').onclick=()=>$('fleet-config-dialog').close();
if($('fc-cancel'))$('fc-cancel').onclick=()=>$('fleet-config-dialog').close();
if($('fc-color'))$('fc-color').oninput=()=>{if($('fc-color-hex'))$('fc-color-hex').textContent=$('fc-color').value;};
if($('fc-mode'))$('fc-mode').onchange=()=>{
  if(fcEditingId)return;
  const currentList=fleetConfigRaw.length?fleetConfigRaw:[];
  if($('fc-mode').value==='SIM'){
    $('fc-host').value='127.0.0.1';
    $('fc-port').value=nextFreeSimPort(currentList);
  }else{
    if($('fc-host').value==='127.0.0.1')$('fc-host').value='192.168.10.101';
    $('fc-port').value=8212;
  }
};
if($('fc-delete'))$('fc-delete').onclick=async()=>{
  if(!fcEditingId)return;
  const currentList=(fleetConfigRaw.length?fleetConfigRaw:[]).map(v=>({...v}));
  const next=currentList.filter(v=>v.vehicle_id!==fcEditingId);
  try{
    await saveFleetConfigList(next);
    $('fleet-config-dialog').close();
  }catch(e){$('fc-error').textContent=e.message;}
};
if($('fleet-config-form'))$('fleet-config-form').onsubmit=async e=>{
  e.preventDefault();
  $('fc-error').textContent='';
  const currentList=(fleetConfigRaw.length?fleetConfigRaw:fleetConfig.map(c=>({vehicle_id:c.id,mode:c.mode||'SIM',host:c.host||'127.0.0.1',port:c.port||8212,color:c.color||'#266549',enabled:c.enabled!==false}))).map(v=>({...v}));
  const entry={
    vehicle_id:$('fc-id').value.trim(),
    mode:$('fc-mode').value,
    host:$('fc-host').value.trim(),
    port:Number($('fc-port').value),
    color:$('fc-color').value,
    enabled:$('fc-enabled').checked,
  };
  const idx=fcEditingId?currentList.findIndex(v=>v.vehicle_id===fcEditingId):-1;
  if(idx>=0)currentList[idx]=entry;
  else currentList.push(entry);
  try{
    await saveFleetConfigList(currentList);
    $('fleet-config-dialog').close();
  }catch(err){$('fc-error').textContent=err.message;}
};
function renderVehiclesPanel(s){
  const grid=$('vehicles-grid');
  if(!grid||role==='agv')return;
  const liveList=s.vehicles||[];
  const liveById=new Map(liveList.map(v=>[v.vehicle_id,v]));
  const cfgList=Array.isArray(s.fleet_config)&&s.fleet_config.length
    ? s.fleet_config
    : liveList.map(v=>({vehicle_id:v.vehicle_id,mode:isSimulatedVehicle(v)?'SIM':'REAL',host:v.host||'127.0.0.1',port:v.port||8212,color:v.color||'#266549',enabled:true}));
  const mergedList=cfgList.map(c=>{
    const live=liveById.get(c.vehicle_id);
    if(live)return {...live,fleet_mode:c.mode,host:c.host,port:c.port,color:c.color,enabled:c.enabled!==false};
    return {vehicle_id:c.vehicle_id,fleet_mode:c.mode,mode:c.mode==='REAL'?'REAL_AGV':'SIMULATION',host:c.host,port:c.port,color:c.color,enabled:c.enabled!==false,online:false,phase:c.enabled===false?'已停用（維修／下線）':'等待連線'};
  });

  const activeList=mergedList.filter(v=>v.enabled!==false);
  const onlineCount=activeList.filter(v=>v.online!==false).length;
  const busyCount=activeList.filter(v=>v.status==='MOVING'||Boolean(v.active)).length;
  const simCount=mergedList.filter(isSimulatedVehicle).length;
  const realCount=mergedList.length-simCount;
  if($('vm-kpi-total'))flowNum($('vm-kpi-total'),mergedList.length,{decimals:0});
  if($('vm-kpi-online'))flowNum($('vm-kpi-online'),onlineCount,{decimals:0});
  if($('vm-kpi-busy'))flowNum($('vm-kpi-busy'),busyCount,{decimals:0});
  if($('vm-kpi-sim'))flowNum($('vm-kpi-sim'),simCount,{decimals:0});
  if($('vm-kpi-real'))flowNum($('vm-kpi-real'),realCount,{decimals:0});

  const filtered=mergedList.filter(v=>{
    const disabled=v.enabled===false;
    const faulted=Boolean(v.faulted||v.execution_fault||v.status==='FAULTED');
    const offline=v.online===false;
    const busyNow=v.status==='MOVING'||Boolean(v.active);
    const chg=Boolean(v.charging);
    if(vmFilter==='busy')return !disabled&&busyNow&&!faulted&&!offline;
    if(vmFilter==='idle')return !disabled&&!busyNow&&!chg&&!faulted&&!offline;
    if(vmFilter==='charging')return !disabled&&chg&&!faulted&&!offline;
    if(vmFilter==='alert')return disabled||faulted||offline;
    return true;
  });

  grid.replaceChildren();
  const isEbd=s.rcs?.roads?.graph?.units==='mm';
  filtered.forEach(v=>{
    const disabled=v.enabled===false;
    const isSim=isSimulatedVehicle(v);
    const offline=!disabled&&v.online===false;
    const faulted=!disabled&&Boolean(v.faulted||v.execution_fault||v.status==='FAULTED');
    const busyNow=!disabled&&(v.status==='MOVING'||Boolean(v.active));
    const charging=!disabled&&Boolean(v.charging);
    const batt=Number.isFinite(v.battery_percent)?v.battery_percent:Number(v.battery||0);
    const card=document.createElement('article');
    card.className='vm-card'+(disabled?' vm-disabled':'')+(faulted?' vm-fault':'')+(offline?' vm-offline':'');

    const head=document.createElement('div');head.className='vm-card-head';
    const title=document.createElement('div');title.className='vm-card-title';
    const dot=document.createElement('span');dot.className='fleet-dot';dot.style.background=v.color||'#266549';
    const nameEl=document.createElement('span');nameEl.textContent=v.vehicle_id+(v.display_name&&v.display_name!==v.vehicle_id?' · '+v.display_name:'');
    title.append(dot,nameEl);
    const badges=document.createElement('div');badges.className='vm-card-badges';
    const modeBadge=document.createElement('span');
    modeBadge.className='badge '+(isSim?'vm-mode-sim':'vm-mode-real');
    modeBadge.textContent=isSim?'模擬車 SIM':'實體車 REAL';
    const stBadge=document.createElement('span');
    stBadge.className='badge '+(disabled?'CANCELED':offline||faulted?'FAILED':busyNow?'RUNNING':charging?'COMPLETED':'');
    stBadge.textContent=disabled?'已停用':offline?'離線':faulted?'故障異常':busyNow?'執行中':charging?'充電中':'待命';
    badges.append(modeBadge,stBadge);
    head.append(title,badges);

    const meta=document.createElement('div');meta.className='vm-meta-grid';
    const nodeTxt=disabled?'—':v.current_node?stationDisplayName(v.current_node)+'（Tag '+v.current_node+'）':(v.station?stationDisplayName(v.station):offline?'—':'行駛路段中');
    const coordTxt=(!disabled&&Number.isFinite(v.x)&&Number.isFinite(v.y))?(isEbd?`${Math.round(v.x)}, ${Math.round(v.y)} mm`:`${Math.round(v.x)}%, ${Math.round(v.y)}%`):'—';
    const rd=v.readiness||{};
    const ctrlTxt=disabled?'已下線':(rd.control_mode||'AUTO')+' / '+(rd.safety_state||'NORMAL');
    const items=[
      ['當前位置',nodeTxt],
      ['即時座標',coordTxt],
      ['電量狀態',disabled?'—':(batt.toFixed(1)+'%'+(charging?'（充電中）':''))],
      ['載貨狀態',disabled?'—':(v.loaded?'載料中':'空車')],
      ['控制與安全',ctrlTxt],
      ['端點位址',(v.host||'127.0.0.1')+':'+(v.port||'—')],
    ];
    items.forEach(([k,val])=>{
      const box=document.createElement('div');box.className='vm-meta-item';
      const sp=document.createElement('span');sp.textContent=k;
      const st=document.createElement('strong');st.textContent=val;
      box.append(sp,st);meta.append(box);
    });

    const taskBox=document.createElement('div');taskBox.className='vm-task-box';
    const activeId=v.active?.task_id||v.task_id||null;
    const prog=Math.max(0,Math.min(100,Math.round(Number(v.progress||0))));
    const tLine=document.createElement('div');
    tLine.textContent=(activeId?('目前任務：'+activeId+' ｜ '):'')+(v.phase||(offline?'離線中':'待命'))+(busyNow?('（'+prog+'%）'):'');
    const bar=document.createElement('div');bar.className='bar';
    const fill=document.createElement('div');fill.style.width=(disabled?0:busyNow?prog:Math.round(batt))+'%';
    if(!busyNow)fill.style.background=batt<25?'#d97706':'#266549';
    bar.append(fill);
    taskBox.append(tLine,bar);

    const actions=document.createElement('div');actions.className='vm-actions';
    if(!disabled){
      const trackBtn=document.createElement('button');trackBtn.type='button';trackBtn.className='button';trackBtn.textContent='在地圖追蹤此車';
      trackBtn.onclick=()=>{observe(v.vehicle_id);setView('overview',true);};
      actions.append(trackBtn);
    }
    if(activeId){
      const canBtn=document.createElement('button');canBtn.type='button';canBtn.className='button danger';canBtn.textContent='取消目前任務';
      canBtn.onclick=async()=>{
        try{await api('/api/cancel/'+encodeURIComponent(activeId),{});showToast('已送出取消任務：'+activeId);await pollOnce();}
        catch(e){showToast('取消失敗：'+e.message,true);}
      };
      actions.append(canBtn);
    }
    if(role==='rcs'){
      const editBtn=document.createElement('button');editBtn.type='button';editBtn.className='button';editBtn.textContent='編輯設定';
      editBtn.onclick=()=>openFleetConfigDialog(v.vehicle_id);
      const toggleBtn=document.createElement('button');toggleBtn.type='button';toggleBtn.className='button'+(disabled?' primary':'');
      toggleBtn.textContent=disabled?'重新啟用':'停用下線';
      toggleBtn.onclick=async()=>{
        const next=cfgList.map(c=>c.vehicle_id===v.vehicle_id?{...c,enabled:disabled}:{...c});
        try{await saveFleetConfigList(next);}catch(e){showToast(e.message,true);}
      };
      actions.append(editBtn,toggleBtn);
    }

    card.append(head,meta,taskBox,actions);

    if(isSim&&!disabled){
      const simBox=document.createElement('div');simBox.className='vm-sim-box';
      const simHead=document.createElement('div');simHead.className='vm-sim-head';
      simHead.innerHTML='<span>模擬測試工具（僅模擬車顯示，實車自動隱藏）</span>';
      const simActions=document.createElement('div');simActions.className='vm-sim-actions';
      if(role==='rcs'&&isEbd){
        const lowBatt=document.createElement('button');lowBatt.type='button';lowBatt.className='button';lowBatt.textContent='設 15% 低電量';
        lowBatt.onclick=()=>runVehicleSimAction(v.vehicle_id,{action:'set_battery',battery:15},v.vehicle_id+' 電量已設為 15%');
        const fullBatt=document.createElement('button');fullBatt.type='button';fullBatt.className='button';fullBatt.textContent='設 95% 滿電';
        fullBatt.onclick=()=>runVehicleSimAction(v.vehicle_id,{action:'set_battery',battery:95},v.vehicle_id+' 電量已設為 95%');
        simActions.append(lowBatt,fullBatt);
        if(v.loaded){
          const clrCargo=document.createElement('button');clrCargo.type='button';clrCargo.className='button';clrCargo.textContent='清除模擬載貨';
          clrCargo.onclick=()=>runVehicleSimAction(v.vehicle_id,{action:'clear_cargo'},v.vehicle_id+' 已清除模擬載貨');
          simActions.append(clrCargo);
        }
        if(faulted){
          const recBtn=document.createElement('button');recBtn.type='button';recBtn.className='button primary';recBtn.textContent='解除模擬故障';
          recBtn.onclick=()=>runVehicleSimAction(v.vehicle_id,{action:'recover'},v.vehicle_id+' 已解除故障');
          simActions.append(recBtn);
        }else{
          const fltBtn=document.createElement('button');fltBtn.type='button';fltBtn.className='button danger';fltBtn.textContent='觸發模擬故障';
          fltBtn.onclick=()=>runVehicleSimAction(v.vehicle_id,{action:'fault',reason:'車輛管理頁手動模擬故障'},v.vehicle_id+' 已觸發模擬故障');
          simActions.append(fltBtn);
        }
      }else if(role==='central'){
        const goRcs=document.createElement('a');goRcs.className='button';goRcs.href=workbenchUrls[8211]+'/#vehicles';goRcs.textContent='前往 RCS 執行單車模擬控制 →';
        simActions.append(goRcs);
      }
      if(v.port){
        const dbgUrl=workbenchUrls[v.port]||('http://'+(v.host||'127.0.0.1')+':'+v.port);
        const dbg=document.createElement('a');dbg.className='button';dbg.href=dbgUrl+'/';dbg.target='_blank';dbg.rel='noopener';
        dbg.textContent='獨立模擬除錯頁 (:'+v.port+') ↗';
        simActions.append(dbg);
      }
      simBox.append(simHead,simActions);
      card.append(simBox);
    }

    grid.append(card);
  });
  if(!filtered.length){
    const empty=document.createElement('div');empty.className='empty';empty.textContent='目前篩選條件下沒有符合的車輛。';
    grid.append(empty);
  }
}
$('observe-vehicle').onchange=()=>observe($('observe-vehicle').value);poll();

function updateTaskKind(){
  const ebd=isEbdMap();
  const workflowOpt=$('task-kind').querySelector('option[value="WORKFLOW"]');
  if(workflowOpt){workflowOpt.disabled=false;workflowOpt.hidden=false;}
  const move=$('task-kind').value==='MOVE';
  const kindPill=$('task-kind-pill');
  if(kindPill){kindPill.className='kind-pill '+(move?'kind-move':'kind-transport');kindPill.textContent=move?'點到點移動':'搬運';}
  $('submit').textContent=ebd?(move?'派車移動 →':'派車搬運 →'):move?'建立移動任務 →':'建立搬運作業 →';
  const ecsDevSet=new Set((typeof workflowSnapshot!=='undefined'&&Array.isArray(workflowSnapshot?.equipment?.devices))?workflowSnapshot.equipment.devices.map(d=>String(d.id).toUpperCase()):[]);
  const mapNodes=snapshot?.rcs?.roads?.graph?.nodes||{};
  const isEcsStationOpt=(opt)=>{
    if(!ecsDevSet.size)return true;
    const val=String(opt.value||'').toUpperCase();
    if(ecsDevSet.has(val)||ecsDevSet.has('TAG_'+val))return true;
    const nodeInfo=mapNodes[opt.value];
    const code=String(nodeInfo?.code||nodeInfo?.station_code||'').toUpperCase();
    if(code&&ecsDevSet.has(code))return true;
    const txtUpper=String(opt.textContent||'').toUpperCase();
    for(const devId of ecsDevSet){if(txtUpper.startsWith(devId+' ')||txtUpper===devId||txtUpper.includes('('+devId+')'))return true;}
    return false;
  };
  for(const id of ['from','to']){
    for(const option of $(id).options){
      if(!ebd){
        option.disabled=!move&&!['A','B','C','WIP','CUT','CNC','OVEN','PACK'].includes(option.value);
      } else {
        option.disabled=!move&&!isEcsStationOpt(option);
      }
      option.hidden=option.disabled;
    }
    if($(id).selectedOptions[0]?.disabled){
      const firstOk=[...$(id).options].find(o=>!o.disabled);
      $(id).value=firstOk?firstOk.value:(ebd?($(id).options[0]?.value||''):(id==='from'?'A':'B'));
    }
  }
  if(ebd&&!move&&$('from').value===$('to').value){
    const alt=[...$('to').options].find(o=>!o.disabled&&o.value!==$('from').value);
    if(alt)$('to').value=alt.value;
  }
  $('requested-vehicle').disabled=false;
  $('demo-batch').hidden=ebd;
  if($('ebd-scenarios'))$('ebd-scenarios').hidden=!(ebd&&role==='rcs');
  if($('ebd-reset'))$('ebd-reset').hidden=!(ebd&&role==='rcs');
  document.querySelector('label[for=from]').textContent=ebd?(move?'實際起點（依車輛當前位置）':'取料站點'):move?'移動起點':'取料站點';
  document.querySelector('label[for=to]').textContent=ebd?(move?'目的地站點':'放料站點'):move?'移動終點':'送達站點';
  $('task-kind-help').textContent=ebd
    ?(move?'場域點到點移動：派車由目前位置沿路網前往目的地站點。':'場域取放料搬運：派車先空車前往取料站取料，再載料送至放料站。')
    :move?'只移動，不取料或放料。車不在起點時會先前往起點，再移到終點；仍須等候道路與點位許可。'
    :'WCS 先確認設備，再協調 RCS 移動與 ECS 模擬取放料交接。';
  updateOrderSummary();
};

$('task-kind').onchange=updateTaskKind;updateTaskKind();
document.addEventListener('workflow-snapshot',()=>{setTimeout(()=>{if(typeof snapshot!=='undefined'&&snapshot){updateTaskKind();render(snapshot);}},0);});

document.querySelectorAll('[data-history-filter]').forEach(btn=>{
  btn.onclick=()=>{
    historyFilter=btn.dataset.historyFilter||'all';
    if(snapshot)render(snapshot);
  };
});
const rerenderHistory=()=>{if(snapshot)render(snapshot);};
if($('history-date'))$('history-date').onchange=rerenderHistory;
if($('history-search'))$('history-search').oninput=rerenderHistory;
if($('history-date-today'))$('history-date-today').onclick=()=>{if($('history-date'))$('history-date').value=labTime(Date.now()).slice(0,10);rerenderHistory();};
if($('history-date-clear'))$('history-date-clear').onclick=()=>{if($('history-date'))$('history-date').value='';if($('history-search'))$('history-search').value='';rerenderHistory();};
const rerenderEvents=()=>{archivedEventsKey='';if(snapshot)renderEventsPanel(snapshot.rcs?.events||[]);};
if($('events-service'))$('events-service').onchange=rerenderEvents;
if($('events-date'))$('events-date').onchange=rerenderEvents;
if($('events-search'))$('events-search').oninput=rerenderEvents;
if($('events-date-today'))$('events-date-today').onclick=()=>{if($('events-date'))$('events-date').value=labTime(Date.now()).slice(0,10);rerenderEvents();};
if($('events-date-clear'))$('events-date-clear').onclick=()=>{if($('events-service'))$('events-service').value='rcs';if($('events-date'))$('events-date').value='';if($('events-search'))$('events-search').value='';rerenderEvents();};
const swapBtn=$('swap-stations');
if(swapBtn){
  swapBtn.onclick=()=>{
    const fromEl=$('from'),toEl=$('to');
    if(!fromEl||!toEl)return;
    const prevFrom=fromEl.value,prevTo=toEl.value;
    if([...fromEl.options].some(o=>o.value===prevTo&&!o.disabled)&&[...toEl.options].some(o=>o.value===prevFrom&&!o.disabled)){
      fromEl.value=prevTo;
      toEl.value=prevFrom;
      requestId=null;
      showToast('已對調起點與終點站。');
    }
  };
}
(function initAuthUi(){
  const pill=$('auth-pill'),dialog=$('auth-dialog'),form=$('auth-login-form');
  if(!pill||!dialog||!form)return;
  let currentOp=null;
  const refreshMe=async()=>{
    try{
      const data=await api('/api/auth/me');
      if(!data.auth_enabled){pill.hidden=true;return;}
      pill.hidden=false;
      currentOp=data.operator||null;
      pill.textContent=currentOp?`${currentOp.username} (${currentOp.role}) · 登出`:'操作員登入';
    }catch{pill.hidden=true;}
  };
  pill.onclick=async()=>{
    if(currentOp){
      if(!window.confirm(`確定登出 ${currentOp.username}？`))return;
      try{await api('/api/auth/logout',{});showToast('已登出操作員帳號。');}
      catch(e){showToast(e.message,true);}
      await refreshMe();
    }else{
      $('auth-dialog-error').textContent='';
      $('auth-password').value='';
      dialog.showModal();
      $('auth-username').focus();
    }
  };
  $('auth-dialog-close').onclick=()=>dialog.close();
  $('auth-dialog-cancel').onclick=()=>dialog.close();
  form.onsubmit=async e=>{
    e.preventDefault();
    const errEl=$('auth-dialog-error'),submitBtn=$('auth-dialog-submit');
    errEl.textContent='';submitBtn.disabled=true;
    try{
      await api('/api/auth/login',{username:$('auth-username').value.trim(),password:$('auth-password').value});
      dialog.close();
      showToast('操作員登入成功。');
      await refreshMe();
    }catch(err){errEl.textContent=err.message;}
    finally{submitBtn.disabled=false;}
  };
  refreshMe();
})();

// Deadlock unlock, CSV export, and 1-click EBD scenario test runners
const unlockBtn=$('unlock-deadlock-btn');
if(unlockBtn){
  unlockBtn.onclick=async()=>{
    const g=snapshot?.rcs?.roads?.graph;
    if(!g||g.units!=='mm')return;
    unlockBtn.disabled=true;
    try{
      const res=await api('/api/maps/simulation',{version:g.version_id,revision:g.revision,request_id:crypto.randomUUID(),action:'unlock_deadlock'});
      showToast(`已解除 ${res.unlocked||0} 筆互鎖任務。`);
      await pollOnce();
    }catch(e){showToast(e.message,true);}
    finally{unlockBtn.disabled=false;}
  };
}
const exportCsvBtn=$('export-tasks-csv');
if(exportCsvBtn){
  exportCsvBtn.onclick=()=>{
    const allTasks=snapshot?.rcs?.tasks||[];
    const dateVal=$('history-date')?.value||'';
    const queryVal=($('history-search')?.value||'').trim().toLowerCase();
    const isProblem=t=>['CANCELED','FAILED','INTERRUPTED'].includes(t.status);
    const isActive=t=>['QUEUED','DISPATCHING','RUNNING'].includes(t.status);
    const tasks=allTasks.filter(t=>{
      const stOk=historyFilter==='all'?true:historyFilter==='active'?isActive(t):historyFilter==='completed'?t.status==='COMPLETED':isProblem(t);
      if(!stOk)return false;
      if(dateVal&&labTime(t.created_at).slice(0,10)!==dateVal)return false;
      if(queryVal){
        const hay=[t.id,t.from,t.to,stationDisplayName(t.from),stationDisplayName(t.to),t.assigned_vehicle,t.status,t.phase,t.note].join(' ').toLowerCase();
        if(!hay.includes(queryVal))return false;
      }
      return true;
    });
    if(!tasks.length){showToast('目前篩選條件下沒有任務紀錄可匯出。',true);return;}
    const esc=s=>'"'+String(s??'').replace(/"/g,'""')+'"';
    const header=['任務編號','類型','優先權','起點','終點','車輛','狀態','進度%','建立時間','完成時間','耗時秒數','說明'];
    const rows=tasks.map(t=>{
      const sec=(t.timing?.completed_at&&t.created_at)?((t.timing.completed_at-t.created_at)/1000).toFixed(1):'';
      return [t.id,t.kind,t.priority||'NORMAL',stationDisplayName(t.from),stationDisplayName(t.to),t.assigned_vehicle||'',t.status,t.progress,labTime(t.created_at),t.timing?.completed_at?labTime(t.timing.completed_at):'',sec,t.phase].map(esc).join(',');
    });
    const csv='\uFEFF'+[header.map(esc).join(','),...rows].join('\r\n');
    const a=document.createElement('a');
    a.href=URL.createObjectURL(new Blob([csv],{type:'text/csv;charset=utf-8'}));
    a.download='agv-tasks-'+new Date().toISOString().slice(0,19).replace(/[:T]/g,'-')+'.csv';
    a.click();
    setTimeout(()=>URL.revokeObjectURL(a.href),1000);
    showToast(`已匯出 ${tasks.length} 筆任務 CSV。`);
  };
}
if(role==='rcs'){
  const ebdTransfers=()=>snapshot?.rcs?.roads?.graph?.nodes?.filter(n=>n.kind==='station'&&['transfer','machine'].includes(n.category))||[];
  const scnStress=$('scn-stress');
  if(scnStress)scnStress.onclick=async()=>{
    const g=snapshot?.rcs?.roads?.graph;const list=ebdTransfers();
    if(!g||g.units!=='mm'||list.length<2){showToast('需至少 2 個取放料站才能壓測。',true);return;}
    scnStress.disabled=true;
    let okCount=0,qCount=0;
    try{
      // Build up to 6 non-overlapping (pickup -> dropoff) pairs and prepare ECS signals cleanly.
      const pairs=[];
      const maxPairs=Math.min(6,Math.floor(list.length/2));
      for(let i=0;i<maxPairs;i++){
        pairs.push([list[i*2].id,list[i*2+1].id]);
      }
      if(!pairs.length)pairs.push([list[0].id,list[1].id]);
      await api('/api/maps/simulation',{
        version:g.version_id,revision:g.revision,request_id:crypto.randomUUID(),
        action:'prep_ecs',
        ready:pairs.map(p=>p[0]),
        empty:pairs.map(p=>p[1]),
      });
      for(let i=0;i<pairs.length;i++){
        const [a,b]=pairs[i];
        try{
          const r=await api('/api/maps/simulation',{version:g.version_id,revision:g.revision,request_id:crypto.randomUUID(),priority:i===pairs.length-1?'URGENT':'NORMAL',action:'transport',from:a,to:b});
          if(r.queued)qCount++; else okCount++;
        }catch{}
      }
      showToast(`並發壓測已送出（已同步 ECS 起點有料／終點無料）：立即派發 ${okCount} 單、排隊／讓位 ${qCount} 單。`);
      await pollOnce();
    }catch(e){showToast(e.message,true);}
    finally{scnStress.disabled=false;}
  };
  const scnYield=$('scn-yield');
  if(scnYield)scnYield.onclick=async()=>{
    const g=snapshot?.rcs?.roads?.graph;const cars=snapshot?.vehicles||[];const list=ebdTransfers();
    if(!g||g.units!=='mm'||cars.length<2||list.length<2){showToast('需至少 2 台車與 2 個站點。',true);return;}
    scnYield.disabled=true;
    try{
      const blocker=cars.find(c=>c.online&&c.status!=='MOVING'&&c.current_node);
      const mover=cars.find(c=>c.online&&c.status!=='MOVING'&&c.vehicle_id!==blocker?.vehicle_id);
      if(!blocker||!mover){showToast('請先等至少 2 台車處於待命狀態。',true);return;}
      const target=list.find(n=>n.id===blocker.current_node)?.id||list[0].id;
      const res=await api('/api/maps/simulation',{version:g.version_id,revision:g.revision,vehicle_id:mover.vehicle_id,request_id:crypto.randomUUID(),action:'move',target});
      showToast(res.queued?`自動讓位測試觸發成功：${res.wait_reason||'等待讓位'}`:`已派發 ${mover.vehicle_id} 前往 Tag ${target}。`);
      await pollOnce();
    }catch(e){showToast(e.message,true);}
    finally{scnYield.disabled=false;}
  };
  const scnCharge=$('scn-charge');
  if(scnCharge)scnCharge.onclick=async()=>{
    const g=snapshot?.rcs?.roads?.graph;const cars=snapshot?.vehicles||[];
    if(!g||g.units!=='mm'||!cars.length){showToast('找不到場域模擬車。',true);return;}
    const targetCar=$('requested-vehicle').value||cars.find(c=>c.online&&c.status!=='MOVING')?.vehicle_id||cars[0].vehicle_id;
    scnCharge.disabled=true;
    try{
      await api('/api/maps/simulation',{version:g.version_id,revision:g.revision,vehicle_id:targetCar,request_id:crypto.randomUUID(),action:'set_battery',battery:15});
      showToast(`已將 ${targetCar} 電量設為 15%，RCS 將自動觸發低電量回充（若充電站被滿電車占用將自動換手）。`);
      await pollOnce();
    }catch(e){showToast(e.message,true);}
    finally{scnCharge.disabled=false;}
  };
  const scnFault=$('scn-fault');
  if(scnFault)scnFault.onclick=async()=>{
    const g=snapshot?.rcs?.roads?.graph;const cars=snapshot?.vehicles||[];
    if(!g||g.units!=='mm'||!cars.length){showToast('找不到場域模擬車。',true);return;}
    const targetCar=$('requested-vehicle').value||cars.find(c=>c.online)?.vehicle_id||cars[0].vehicle_id;
    scnFault.disabled=true;
    try{
      await api('/api/maps/simulation',{version:g.version_id,revision:g.revision,vehicle_id:targetCar,request_id:crypto.randomUUID(),action:'fault',reason:'本機情境測試：模擬驅動異常'});
      showToast(`已對 ${targetCar} 注入模擬故障，可於車況卡點「解除故障並復歸」驗證復歸流程。`,true);
      await pollOnce();
    }catch(e){showToast(e.message,true);}
    finally{scnFault.disabled=false;}
  };
  const scnResetEnv=$('scn-reset-env');
  if(scnResetEnv)scnResetEnv.onclick=async()=>{
    const g=snapshot?.rcs?.roads?.graph;
    if(!g||g.units!=='mm'){showToast('請先啟用場域地圖。',true);return;}
    scnResetEnv.disabled=true;
    try{
      const r=await api('/api/maps/simulation',{version:g.version_id,revision:g.revision,request_id:crypto.randomUUID(),action:'reset_env'});
      showToast(`測試環境已重置：取消 ${r.canceled||0} 筆任務、${r.reset_vehicles||0} 台模擬車歸位並重設 ECS。`);
      await pollOnce();
      if(typeof refreshWorkflow==='function')await refreshWorkflow();
    }catch(e){showToast(e.message,true);}
    finally{scnResetEnv.disabled=false;}
  };
}

document.title=(role==='central'?'外部介接入口':role==='rcs'?'RCS 車隊調度':ownVehicle+' 車端操作')+'｜AGV 調度工作台';
