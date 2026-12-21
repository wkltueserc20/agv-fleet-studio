let mapZoom=1,mapFitWidth=0,mapFitHeight=0;
let factoryView='2d';
let isoAngleDeg=0;
let isoPitch=1;
let isoOrbitMode=false;
let isoDraggingOrbit=false;
let isoDragRaf=0;
// A host cookie shares this display preference across the workbench's local ports.
const factoryViewCookie='agv_fleet_factory_view';
function savedFactoryView(){
  try {
    const entry=document.cookie.split(';').map(cookie=>cookie.trim())
      .find(cookie=>cookie.startsWith(factoryViewCookie+'='));
    const view=entry?.slice(factoryViewCookie.length+1);
    return view==='2d'||view==='3d'?view:null;
  } catch {
    return null;
  }
}

const factoryViewport=$('map-viewport');
const factoryToolbar=$('factory-count').parentElement;
const viewSwitch=document.createElement('div');
viewSwitch.className='factory-view-switch';
viewSwitch.setAttribute('role','group');
viewSwitch.setAttribute('aria-label','地圖視角');
const viewButtons=new Map();
for(const view of ['2d','3d']){
  const button=document.createElement('button');
  button.type='button';
  button.textContent=view.toUpperCase();
  button.setAttribute('aria-label',view==='2d'?'2D 平面地圖':'3D 等角地圖');
  button.setAttribute('aria-pressed',String(view===factoryView));
  button.onclick=()=>{
    setFactoryView(view);
    try {
      document.cookie=`${factoryViewCookie}=${view}; Path=/; Max-Age=31536000; SameSite=Lax`;
    } catch {
      // The current page can still switch views when storage is unavailable.
    }
  };
  viewButtons.set(view,button);
  viewSwitch.append(button);
}
if(role!=='agv')factoryToolbar.prepend(viewSwitch);

const isoRotateBox=document.createElement('div');
isoRotateBox.className='factory-zoom';
isoRotateBox.id='iso-rotate-controls';
isoRotateBox.hidden=true;
const isoOrbitBtn=document.createElement('button');
isoOrbitBtn.type='button';isoOrbitBtn.id='iso-orbit-toggle';isoOrbitBtn.textContent='手拉旋轉';isoOrbitBtn.title='切換左鍵拖曳模式：開啟後左鍵拖曳即可任意旋轉與俯仰 3D 視角（平常也隨時可用滑鼠右鍵或 Shift+左鍵拖曳旋轉）';isoOrbitBtn.setAttribute('aria-pressed','false');
const isoAngleLabel=document.createElement('button');
isoAngleLabel.type='button';isoAngleLabel.id='iso-angle-label';isoAngleLabel.textContent='↺ 0°';isoAngleLabel.title='點擊一鍵重置 3D 視角（0°、預設俯角與全圖）';isoAngleLabel.setAttribute('aria-label','重設 3D 視角角度');
function applyIsoCamera(){
  isoAngleLabel.textContent='↺ '+Math.round(isoAngleDeg)+'°';
  isoGraphKey='';
  if(snapshot)renderFactoryIso(snapshot);
}
function scheduleIsoCamera(){
  isoAngleLabel.textContent='↺ '+Math.round(isoAngleDeg)+'°';
  if(isoDragRaf)return;
  isoDragRaf=requestAnimationFrame(()=>{
    isoDragRaf=0;
    isoGraphKey='';
    if(snapshot)renderFactoryIso(snapshot);
  });
}
function resetFactoryIsoCamera(){
  isoAngleDeg=0;isoPitch=1;
  sizeFactoryMap(true);
  applyIsoCamera();
}
isoOrbitBtn.onclick=()=>{
  isoOrbitMode=!isoOrbitMode;
  isoOrbitBtn.setAttribute('aria-pressed',String(isoOrbitMode));
  isoOrbitBtn.style.background=isoOrbitMode?'#266549':'';
  isoOrbitBtn.style.color=isoOrbitMode?'#fff':'';
  factoryViewport.style.cursor=factoryView==='3d'&&isoOrbitMode?'grab':'';
};
isoAngleLabel.onclick=resetFactoryIsoCamera;
isoRotateBox.append(isoOrbitBtn,isoAngleLabel);
const isoLabelToggle=document.createElement('button');
isoLabelToggle.type='button';isoLabelToggle.id='map-labels-toggle';isoLabelToggle.textContent='標籤：自動分層';isoLabelToggle.title='切換地圖標籤顯示層級：自動分層（依縮放隱藏路徑數字）／全部顯示／僅顯示車輛';isoLabelToggle.setAttribute('aria-pressed','false');
let mapLabelMode='auto',showSafetyRings=false;
function declutter2dLabels(){
  const map=$('factory-map');
  if(!map)return;
  const nodes=[...map.querySelectorAll('.factory-station')];
  nodes.forEach(n=>n.classList.remove('label-crowded'));
  if(factoryView!=='2d'||mapLabelMode!=='auto'||mapZoom>=1.35)return;
  const priority=el=>{
    if(el.classList.contains('occupied')||el.classList.contains('reserved')||el.classList.contains('target'))return 0;
    const cat=el.dataset.category||'';
    if(['charging','standby','idle','machine','transfer'].includes(cat))return 1;
    return 2;
  };
  const visible=nodes.filter(el=>el.offsetWidth>0&&el.offsetHeight>0).sort((a,b)=>priority(a)-priority(b));
  const placed=[];
  const pad=3;
  for(const el of visible){
    const r=el.getBoundingClientRect();
    const hit=placed.some(p=>!(r.right+pad<p.left||r.left-pad>p.right||r.bottom+pad<p.top||r.top-pad>p.bottom));
    if(hit){
      el.classList.add('label-crowded');
    }else{
      placed.push({left:r.left,right:r.right,top:r.top,bottom:r.bottom});
    }
  }
}
function applyMapLabelMode(){
  const far=mapLabelMode==='auto'&&mapZoom<1.25;
  const minimal=mapLabelMode==='minimal';
  for(const el of [$('factory-map'),isoMap]){
    if(!el)continue;
    el.classList.toggle('labels-lod-far',far);
    el.classList.toggle('labels-minimal',minimal);
    el.classList.toggle('hide-map-labels',minimal);
  }
  isoLabelToggle.textContent=mapLabelMode==='auto'?(far?'標籤：自動（精簡）':'標籤：自動（詳細）'):mapLabelMode==='all'?'標籤：全部顯示':'標籤：僅車輛';
  isoLabelToggle.setAttribute('aria-pressed',String(mapLabelMode!=='all'));
  requestAnimationFrame(declutter2dLabels);
}
isoLabelToggle.onclick=()=>{
  mapLabelMode=mapLabelMode==='auto'?'all':mapLabelMode==='all'?'minimal':'auto';
  applyMapLabelMode();
};
const safetyRingToggle=document.createElement('button');
safetyRingToggle.type='button';safetyRingToggle.id='safety-ring-toggle';safetyRingToggle.textContent='安全圈';safetyRingToggle.title='顯示每台 AGV 的 1,250 mm 安全防撞包絡圈';safetyRingToggle.setAttribute('aria-pressed','false');
safetyRingToggle.onclick=()=>{
  showSafetyRings=!showSafetyRings;
  safetyRingToggle.setAttribute('aria-pressed',String(showSafetyRings));
  safetyRingToggle.style.background=showSafetyRings?'#d97706':'';
  safetyRingToggle.style.color=showSafetyRings?'#fff':'';
  safetyRingToggle.style.borderColor=showSafetyRings?'#d97706':'';
  if(snapshot){refresh2dVehicleSizes();renderFactoryIso(snapshot);}
};
const speedSwitch=document.createElement('div');
speedSwitch.className='speed-switch';
speedSwitch.id='sim-speed-switch';
speedSwitch.title='模擬行駛速度倍率（場域模擬）';
speedSwitch.hidden=true;
const speedButtons=new Map();
for(const mult of [1,2,4]){
  const btn=document.createElement('button');
  btn.type='button';btn.textContent=mult+'×';
  btn.setAttribute('aria-pressed',String(mult===1));
  btn.onclick=async()=>{
    const g=snapshot?.rcs?.roads?.graph;
    if(!g||g.units!=='mm')return;
    try{
      await api('/api/maps/simulation',{version:g.version_id,revision:g.revision,request_id:crypto.randomUUID(),action:'speed',speed:mult});
      for(const [m,b] of speedButtons)b.setAttribute('aria-pressed',String(m===mult));
      if(typeof showToast==='function')showToast('模擬速度已切換為 '+mult+'×');
    }catch(e){if(typeof showToast==='function')showToast(e.message,true);}
  };
  speedButtons.set(mult,btn);
  speedSwitch.append(btn);
}
if(role!=='agv'){
  viewSwitch.after(isoRotateBox);
  isoRotateBox.after(isoLabelToggle);
  isoLabelToggle.after(safetyRingToggle);
  if(role==='rcs')safetyRingToggle.after(speedSwitch);
}

function activeFactoryMap(){return $(factoryView==='3d'?'factory-iso':'factory-map');}
function setFactoryView(view){
  if(!view||view===factoryView)return;
  factoryView=view;
  $('factory-map').hidden=view==='3d';
  $('factory-iso').hidden=view==='2d';
  isoNotice.hidden=view==='2d';
  isoModels.hidden=view==='2d';
  isoRotateBox.hidden=view==='2d';
  for(const [key,button] of viewButtons)button.setAttribute('aria-pressed',String(key===view));
  $('map-focus').value='all';
  sizeFactoryMap(true);
  if(view==='3d'){
    showFactoryModels();
    renderFactoryIso(snapshot);
    factoryModels.loadAgv().then(loaded=>{
      if(!loaded)return;
      const scale=currentIsoModelScale();
      for(const marker of isoVehicles.values()){
        if(marker.kind==='agv')updateFactoryModel(marker.body,'agv',0,0,marker.yaw,scale);
      }
      const thumbnail=isoModels.querySelector('[data-equipment-model="agv"]');
      if(thumbnail)thumbnail.src=factoryModels.sprite('agv',0,true).href;
    });
    factoryModels.loadRoller().then(loaded=>{
      if(!loaded)return;
      const scale=currentIsoModelScale();
      for(const marker of isoVehicles.values()){
        if(marker.kind==='roller')updateFactoryModel(marker.body,'roller',0,0,marker.yaw,scale);
      }
      const thumbnail=isoModels.querySelector('[data-equipment-model="roller"]');
      if(thumbnail)thumbnail.src=factoryModels.sprite('roller',0,true).href;
    });
  }
}

function sizeFactoryMap(reset=false){
  const viewport=$('map-viewport');if(!viewport||!viewport.clientWidth)return;
  if(reset){mapZoom=1;mapFitWidth=viewport.clientWidth;mapFitHeight=viewport.clientHeight;}
  const map=activeFactoryMap();map.style.setProperty('--canvas-width',Math.round(mapFitWidth*mapZoom)+'px');map.style.setProperty('--canvas-height',Math.round(mapFitHeight*mapZoom)+'px');
  $('map-zoom-label').textContent=Math.round(mapZoom*100)+'%';
  if(reset){viewport.scrollLeft=0;viewport.scrollTop=0;}
  if(typeof applyMapLabelMode==='function')applyMapLabelMode();
  if(typeof refresh2dVehicleSizes==='function')refresh2dVehicleSizes();
}
function zoomFactory(factor){const v=$('map-viewport'),map=activeFactoryMap(),oldWidth=map.offsetWidth,oldHeight=map.offsetHeight;if(!oldWidth||!oldHeight)return;const cx=(v.scrollLeft+v.clientWidth/2)/oldWidth,cy=(v.scrollTop+v.clientHeight/2)/oldHeight;mapZoom=Math.max(.75,Math.min(3,mapZoom*factor));sizeFactoryMap();v.scrollLeft=cx*map.offsetWidth-v.clientWidth/2;v.scrollTop=cy*map.offsetHeight-v.clientHeight/2;}
function expandFactory(open){document.body.classList.toggle('map-expanded',open);$('map-expand').textContent=open?'退出大圖':'大圖檢視';$('map-expand').setAttribute('aria-expanded',String(open));requestAnimationFrame(()=>sizeFactoryMap(true));}
$('map-expand').onclick=()=>expandFactory(!document.body.classList.contains('map-expanded'));
$('map-order').hidden=role==='agv';$('map-order').onclick=()=>{expandFactory(false);if(window.matchMedia('(max-width:760px)').matches)setComposer(true);else{$('from').focus();$('order-panel').scrollIntoView({block:'nearest'});}};
$('map-zoom-in').onclick=()=>zoomFactory(1.25);$('map-zoom-out').onclick=()=>zoomFactory(.8);$('map-fit').onclick=()=>{$('map-focus').value='all';sizeFactoryMap(true);};
let sceneGraphRef=null,sceneTransform=null;
function getSceneTransform(graph){
  if(!graph||graph.units!=='mm')return null;
  if(sceneGraphRef===graph&&sceneTransform)return sceneTransform;
  const xs=graph.nodes.map(n=>n.x).filter(Number.isFinite);
  const ys=graph.nodes.map(n=>n.y).filter(Number.isFinite);
  if(!xs.length||!ys.length)return null;
  const padMm=2400;
  const minX=Math.min(...xs)-padMm,maxX=Math.max(...xs)+padMm;
  const minY=Math.min(...ys)-padMm,maxY=Math.max(...ys)+padMm;
  const span=Math.max(maxX-minX,maxY-minY,1);
  const scale=86/span;
  // SimuLab sprite camera (0.30 px/cm = 30 px/m); isometric scene is ~5.08 px per scene unit.
  const pxPerMeter=1000*scale*5.08;
  const modelScale=Math.max(0.28,Math.min(0.95,pxPerMeter/30));
  sceneGraphRef=graph;
  sceneTransform={cx:(minX+maxX)/2,cy:(minY+maxY)/2,scale,modelScale};
  return sceneTransform;
}
function currentIsoModelScale(graph=snapshot?.rcs?.roads?.graph){
  return getSceneTransform(graph)?.modelScale??1;
}
function scenePoint(graph,x,y){
  const t=getSceneTransform(graph);
  if(!t)return [x,y];
  return [50+(x-t.cx)*t.scale,50-(y-t.cy)*t.scale];
}
function headingDegToWorldYaw(deg){
  // Cartesian heading (0=East +X, +90=North +Y) -> scene yaw (0=East +sx, +pi/2=South +sy).
  const step=Math.PI/4;
  const turns=Math.round((-deg*Math.PI/180)/step);
  return ((turns%8)+8)%8*step;
}
const AGV_DIMENSIONS_MM={
  'AGV-001':{length:1476,width:1076,style:'forklift'},
  'AGV-002':{length:1100,width:800,style:'latent'},
  'AGV-003':{length:1046,width:1046,style:'roller'},
  'AGV-004':{length:1385,width:1076,style:'forklift'},
  'AGV-005':{length:1000,width:760,style:'latent'},
};
const agv2dYawCache=new Map();
function vehicleWorldYaw(vehicle,graph,fallbackYaw=0){
  let worldYaw=fallbackYaw;
  if(!vehicle||!graph)return worldYaw;
  const edgeIds=vehicle.road_edge||[];
  const findNode=id=>graph.nodes?.find(n=>n.id===id);
  const from=edgeIds[0]?findNode(edgeIds[0]):null;
  const to=edgeIds[1]?findNode(edgeIds[1]):null;
  if(vehicle.online&&from&&to){
    const edgeDeg=graph.edge_headings?.[edgeIds[0]+'->'+edgeIds[1]];
    if(Number.isFinite(edgeDeg)){
      worldYaw=headingDegToWorldYaw(edgeDeg);
    }else{
      const [fx,fy]=scenePoint(graph,from.x,from.y);
      const [tx,ty]=scenePoint(graph,to.x,to.y);
      const step=graph.units==='mm'?(Math.PI/4):(Math.PI/2);
      const count=graph.units==='mm'?8:4;
      const turns=Math.round(Math.atan2(ty-fy,tx-fx)/step);
      worldYaw=((turns+count)%count)*step;
    }
  }else if(vehicle.online&&graph.units==='mm'&&vehicle.current_node){
    const parked=findNode(vehicle.current_node);
    if(parked&&Number.isFinite(parked.heading_deg)){
      worldYaw=headingDegToWorldYaw(parked.heading_deg);
    }else if(parked&&parked.kind==='station'){
      const [ux,uy]=stationFrontVector(graph,parked);
      const turns=Math.round(Math.atan2(-uy,ux)/(Math.PI/4));
      worldYaw=((turns+8)%8)*(Math.PI/4);
    }
  }
  return worldYaw;
}
function build2dAgvSvg(color,style,loaded){
  const ns='http://www.w3.org/2000/svg';
  const svg=document.createElementNS(ns,'svg');
  svg.setAttribute('viewBox','0 0 100 72');
  svg.setAttribute('preserveAspectRatio','none');
  svg.setAttribute('class','agv-2d-body');
  const el=(tag,attrs)=>{const n=document.createElementNS(ns,tag);for(const [k,v] of Object.entries(attrs))n.setAttribute(k,String(v));return n;};
  // Chassis body (front = right side +X)
  if(style==='forklift'){
    // Rear counterweight + main body + two front forks pointing right (+X)
    svg.append(
      el('rect',{x:4,y:8,width:62,height:56,rx:9,fill:color,stroke:'#f5f9f2','stroke-width':3}),
      el('rect',{x:66,y:15,width:30,height:10,rx:3,fill:'#33483f',stroke:'#e6efe8','stroke-width':2}),
      el('rect',{x:66,y:47,width:30,height:10,rx:3,fill:'#33483f',stroke:'#e6efe8','stroke-width':2})
    );
  }else if(style==='roller'){
    // Square/compact roller chassis + roller conveyor bars + front bumper
    svg.append(
      el('rect',{x:6,y:6,width:84,height:60,rx:10,fill:color,stroke:'#f5f9f2','stroke-width':3}),
      el('line',{x1:22,y1:16,x2:22,y2:56,stroke:'rgba(255,255,255,.45)','stroke-width':3}),
      el('line',{x1:36,y1:16,x2:36,y2:56,stroke:'rgba(255,255,255,.45)','stroke-width':3}),
      el('line',{x1:50,y1:16,x2:50,y2:56,stroke:'rgba(255,255,255,.45)','stroke-width':3})
    );
  }else{
    svg.append(el('rect',{x:5,y:7,width:86,height:58,rx:11,fill:color,stroke:'#f5f9f2','stroke-width':3}));
  }
  // Cargo indicator on deck when loaded
  if(loaded){
    svg.append(el('rect',{x:16,y:16,width:40,height:40,rx:5,fill:'#d79e43',stroke:'#fff6df','stroke-width':2.5}));
  }
  // Bright front nose bumper + directional heading chevron pointing +X (front)
  svg.append(
    el('rect',{x:style==='forklift'?59:83,y:12,width:7,height:48,rx:3,fill:'#d9efad'}),
    el('polygon',{points:'54,23 76,36 54,49',fill:'#ffffff',stroke:'#163024','stroke-width':2,'stroke-linejoin':'round'})
  );
  return svg;
}
function render2dVehicleMarker(cfg,index,v,graph){
  let marker=$('car-'+cfg.id);
  if(!marker){
    marker=document.createElement('div');
    marker.id='car-'+cfg.id;
    marker.className='car fleet-car agv-2d-real';
    marker.onclick=()=>observe(cfg.id);
    $('fleet-markers').append(marker);
  }else if(!marker.classList.contains('agv-2d-real')){
    marker.classList.add('agv-2d-real');
  }
  marker.hidden=!v.online;
  if(!v.online)return;
  const [mx,my]=(Number.isFinite(v.x)&&Number.isFinite(v.y))?scenePoint(graph,v.x,v.y):[0,0];
  const isLoaded=Boolean(v.loaded)||v.phase==='搬運至目的地'||v.phase==='放料中（模擬）';
  const modelId=vehicleModelId(cfg.id,graph);
  const spec=AGV_DIMENSIONS_MM[modelId]||{length:1476,width:1076,style:'forklift'};
  const prevYaw=agv2dYawCache.get(cfg.id)??0;
  const worldYaw=vehicleWorldYaw(v,graph,prevYaw);
  agv2dYawCache.set(cfg.id,worldYaw);

  const mapEl=$('factory-map');
  const t=getSceneTransform(graph);
  let wPx=46,hPx=32;
  if(graph?.units==='mm'&&t&&mapEl&&mapEl.offsetWidth>0&&mapEl.offsetHeight>0){
    const pxPerMmX=(t.scale/100)*mapEl.offsetWidth;
    const pxPerMmY=(t.scale/100)*mapEl.offsetHeight;
    const c=Math.cos(worldYaw),s=Math.sin(worldYaw);
    const scaleAlong=Math.hypot(c*pxPerMmX,s*pxPerMmY);
    const scaleAcross=Math.hypot(-s*pxPerMmX,c*pxPerMmY);
    wPx=Math.max(16,spec.length*scaleAlong);
    hPx=Math.max(12,spec.width*scaleAcross);
  }
  marker.style.left=mx+'%';
  marker.style.top=my+'%';
  marker.style.width=wPx.toFixed(1)+'px';
  marker.style.height=hPx.toFixed(1)+'px';
  marker.style.transform='translate(-50%,-50%)';
  marker.classList.toggle('loaded',isLoaded);
  marker.classList.toggle('observed',observed===cfg.id);
  const shortId='CT-0'+(index+1);
  const sig=spec.style+':'+(isLoaded?'1':'0')+':'+cfg.color;
  if(marker.dataset.svgSig!==sig){
    marker.dataset.svgSig=sig;
    marker.replaceChildren(build2dAgvSvg(cfg.color,spec.style,isLoaded));
    const lbl=document.createElement('span');
    lbl.className='agv-2d-label';
    lbl.textContent=shortId;
    marker.append(lbl);
  }
  const bodySvg=marker.querySelector('.agv-2d-body');
  if(bodySvg)bodySvg.style.transform=`rotate(${(worldYaw*180/Math.PI).toFixed(1)}deg)`;
  let ringEl=marker.querySelector('.agv-2d-safety-ring');
  if(showSafetyRings&&graph?.units==='mm'&&t&&mapEl&&mapEl.offsetWidth>0&&mapEl.offsetHeight>0){
    if(!ringEl){ringEl=document.createElement('span');ringEl.className='agv-2d-safety-ring';marker.prepend(ringEl);}
    const dX=(2500*t.scale/100)*mapEl.offsetWidth;
    const dY=(2500*t.scale/100)*mapEl.offsetHeight;
    ringEl.style.width=dX.toFixed(1)+'px';
    ringEl.style.height=dY.toFixed(1)+'px';
    ringEl.hidden=false;
  }else if(ringEl){
    ringEl.hidden=true;
  }
  const degLabel=Math.round(((-worldYaw*180/Math.PI)%360+360)%360);
  marker.title=`${cfg.id}（${modelId} · ${spec.length}×${spec.width} mm · 車頭 ${degLabel}°）`;
}
function refresh2dVehicleSizes(){
  if(factoryView!=='2d'||!snapshot?.rcs?.roads?.graph)return;
  const graph=snapshot.rcs.roads.graph;
  const cars=snapshot.vehicles||[];
  fleetConfig.forEach((cfg,index)=>{
    const v=cars.find(item=>item.vehicle_id===cfg.id);
    if(v)render2dVehicleMarker(cfg,index,v,graph);
  });
}
function stationFrontVector(graph,node){
  if(Number.isFinite(node.heading_deg)){
    const rad=node.heading_deg*Math.PI/180;
    return [Math.cos(rad),Math.sin(rad)];
  }
  const byId=new Map(graph.nodes.map(n=>[n.id,n]));
  const neighbors=[];
  for(const e of graph.edges||[]){
    if(e.to===node.id&&byId.has(e.from))neighbors.push({n:byId.get(e.from),incoming:true});
    else if(e.from===node.id&&e.bidirectional&&byId.has(e.to))neighbors.push({n:byId.get(e.to),incoming:true});
    else if(e.from===node.id&&byId.has(e.to))neighbors.push({n:byId.get(e.to),incoming:false});
  }
  if(!neighbors.length)return [0,1];
  const dist=item=>Math.hypot(node.x-item.n.x,node.y-item.n.y);
  const pool=neighbors.filter(item=>item.n.kind==='junction'&&item.incoming);
  const chosen=(pool.length?pool:neighbors.filter(item=>item.n.kind==='junction').length?neighbors.filter(item=>item.n.kind==='junction'):neighbors)
    .sort((a,b)=>dist(a)-dist(b))[0].n;
  const dx=node.x-chosen.x,dy=node.y-chosen.y,len=Math.hypot(dx,dy);
  if(len<1)return [0,1];
  return [dx/len,dy/len];
}
const EQUIPMENT_DIMENSIONS_MM={
  'EQP-001':{depth:1400,width:1800,offset:1450},
  'EQP-002':{depth:1400,width:1500,offset:1450},
  'EQP-003':{depth:1500,width:1600,offset:1500},
  'EQP-004':{depth:1400,width:1800,offset:1450},
  'EQP-005':{depth:1600,width:1600,offset:1550},
  'EQP-006':{depth:550,width:650,offset:950},
  'EQP-007':{depth:550,width:650,offset:950},
  'EQP-008':{depth:1200,width:1400,offset:1350},
  'EQP-009':{depth:1000,width:900,offset:1200},
};
function stationHasEquipment(node){
  return node.category==='charging'||['transfer','machine'].includes(node.category)||Boolean(node.model_id||node.equipment_side);
}
function stationModelId(node){
  return node.model_id||(node.category==='charging'?'EQP-006':'EQP-004');
}
function stationEquipmentPlacement(graph,node){
  const [ux,uy]=stationFrontVector(graph,node);
  const modelId=stationModelId(node);
  const spec=EQUIPMENT_DIMENSIONS_MM[modelId]||{depth:1400,width:1800,offset:1450};
  const side=node.equipment_side||(node.category==='charging'?'right':'front');
  if(side==='center'){
    const horizontal=Math.abs(ux)>=Math.abs(uy);
    return {
      x:node.x,y:node.y,
      w:horizontal?spec.depth:spec.width,
      h:horizontal?spec.width:spec.depth,
      ux,uy,px:ux,py:uy,side:'center',modelId
    };
  }
  let px=ux,py=uy;
  if(side==='rear'){px=-ux;py=-uy;}
  else if(side==='right'){px=uy;py=-ux;}
  else if(side==='left'){px=-uy;py=ux;}
  const horizontal=Math.abs(px)>=Math.abs(py);
  return {
    x:node.x+px*spec.offset,
    y:node.y+py*spec.offset,
    w:horizontal?spec.depth:spec.width,
    h:horizontal?spec.width:spec.depth,
    ux,uy,px,py,side,modelId
  };
}
$('map-focus').onchange=()=>{
  const graph=snapshot?.rcs?.roads?.graph;
  let point;
  if(graph?.units==='mm'){
    const groups={machine:['machine','transfer'],charging:['charging'],standby:['standby','waypoint'],idle:['idle','yield','passing']};
    const wanted=groups[$('map-focus').value];
    if(wanted){
      const hits=graph.nodes.filter(n=>n.kind==='station'&&wanted.includes(n.category)).map(n=>scenePoint(graph,n.x,n.y));
      point=hits.length?[hits.reduce((a,p)=>a+p[0],0)/hits.length,hits.reduce((a,p)=>a+p[1],0)/hits.length]:[50,50];
    }
  }else{
    const regions={machine:[48,18],charging:[93,51],standby:[25,92],idle:[70,92]};
    point=regions[$('map-focus').value];
  }
  if(!point){sizeFactoryMap(true);return;}
  mapZoom=1.65;
  sizeFactoryMap();
  const map=activeFactoryMap();
  let [x,y]=point.map(value=>value/100);
  if(factoryView==='3d'){
    const [px,py]=projectFactory(...point);
    const matrix=factoryIso.getScreenCTM();
    if(matrix){
      const screen=new DOMPoint(px,py).matrixTransform(matrix);
      const bounds=map.getBoundingClientRect();
      x=(screen.x-bounds.left)/map.offsetWidth;
      y=(screen.y-bounds.top)/map.offsetHeight;
    }
  }
  factoryViewport.scrollLeft=map.offsetWidth*x-factoryViewport.clientWidth/2;
  factoryViewport.scrollTop=map.offsetHeight*y-factoryViewport.clientHeight/2;
};
document.addEventListener('keydown',e=>{if(e.key==='Escape')expandFactory(false);});
let mapDrag=null;
$('map-viewport').addEventListener('contextmenu',e=>{
  if(factoryView==='3d')e.preventDefault();
});
$('map-viewport').addEventListener('pointerdown',e=>{
  if(e.target.closest('[data-iso-vehicle]'))return;
  const v=$('map-viewport');
  const wantOrbit=factoryView==='3d'&&(e.button===2||(e.button===0&&(isoOrbitMode||e.shiftKey)));
  if(wantOrbit){
    isoDraggingOrbit=true;
    mapDrag={mode:'orbit',x:e.clientX,y:e.clientY,angle:isoAngleDeg,pitch:isoPitch};
    v.setPointerCapture(e.pointerId);
    v.classList.add('dragging');
    e.preventDefault();
    return;
  }
  if(e.pointerType!=='mouse'||e.button!==0)return;
  mapDrag={mode:'pan',x:e.clientX,y:e.clientY,left:v.scrollLeft,top:v.scrollTop};
  v.setPointerCapture(e.pointerId);
  v.classList.add('dragging');
  e.preventDefault();
});
$('map-viewport').addEventListener('pointermove',e=>{
  if(!mapDrag)return;
  const v=$('map-viewport');
  if(mapDrag.mode==='orbit'){
    const dx=e.clientX-mapDrag.x,dy=e.clientY-mapDrag.y;
    isoAngleDeg=((mapDrag.angle+dx*0.45)%360+360)%360;
    isoPitch=Math.max(0.55,Math.min(1.65,mapDrag.pitch+dy*0.004));
    scheduleIsoCamera();
    return;
  }
  v.scrollLeft=mapDrag.left-(e.clientX-mapDrag.x);
  v.scrollTop=mapDrag.top-(e.clientY-mapDrag.y);
});
function endMapDrag(){
  const wasOrbit=mapDrag?.mode==='orbit';
  mapDrag=null;
  isoDraggingOrbit=false;
  $('map-viewport').classList.remove('dragging');
  if(wasOrbit)applyIsoCamera();
}
$('map-viewport').addEventListener('pointerup',endMapDrag);$('map-viewport').addEventListener('pointercancel',endMapDrag);
$('map-viewport').addEventListener('wheel',e=>{
  if(e.ctrlKey||!e.shiftKey){
    e.preventDefault();
    const v=$('map-viewport'),map=activeFactoryMap();
    const rect=v.getBoundingClientRect();
    const cx=e.clientX-rect.left+v.scrollLeft,cy=e.clientY-rect.top+v.scrollTop;
    const rx=map.offsetWidth?cx/map.offsetWidth:0.5,ry=map.offsetHeight?cy/map.offsetHeight:0.5;
    const factor=e.deltaY<0?1.15:1/1.15;
    mapZoom=Math.max(0.6,Math.min(4,mapZoom*factor));
    sizeFactoryMap();
    v.scrollLeft=map.offsetWidth*rx-(e.clientX-rect.left);
    v.scrollTop=map.offsetHeight*ry-(e.clientY-rect.top);
  }
},{passive:false});
new ResizeObserver(()=>{if(mapZoom===1)sizeFactoryMap(true);}).observe($('map-viewport'));
requestAnimationFrame(()=>sizeFactoryMap(true));
function showFactoryMapVersion(graph){
  const badge=$('factory-active-map');
  if(!badge)return;
  const ebdSuffix=graph?.units==='mm'?'（場域地圖）':'';
  const text=graph&&Number.isInteger(graph.version_id)
    ? '派車地圖 · 版本 '+graph.version_id+' · '+(graph.version_name||'未命名')+ebdSuffix
    : badge.dataset.lastVersion
      ? badge.dataset.lastVersion+'（RCS 離線，保留上次地圖）'
      : '等待 RCS 派車地圖';
  if(graph&&Number.isInteger(graph.version_id))badge.dataset.lastVersion=text;
  if(badge.textContent!==text)badge.textContent=text;
  const link=$('factory-map-manage-link');
  if(link){
    link.href=role==='rcs'?'/map-management#map-preview-title':workbenchUrls[8211]+'/map-management#map-preview-title';
    link.textContent=graph?.units==='mm'?'地圖管理與版本切換 →':'預覽匯入地圖 →';
  }
}
function buildFactoryStations(graph){
  agv2dYawCache.clear();
  const map=$('factory-map');map.querySelectorAll('[data-node]').forEach(n=>n.remove());map.querySelectorAll('.junction-marker').forEach(n=>n.remove());map.querySelectorAll('.ebd-equipment-2d').forEach(n=>n.remove());
  const isEbd=graph.units==='mm';
  const t=getSceneTransform(graph);
  map.querySelectorAll('.factory-zone').forEach(z=>{z.hidden=isEbd;});
  const keyJunction=$('factory-key-junction');
  if(keyJunction)keyJunction.textContent=isEbd?'○ Tag 路徑點':'○ J1–J18 路徑點';
  const categories={machine:'生產機台',transfer:'取放料站',warehouse:'倉儲',charging:'充電停靠',standby:'待命區',idle:'空閒停車區',passing:'避讓點',yield:'避讓點',waypoint:'路徑起點'};
  const cssCategoryMap={transfer:'machine',yield:'passing',waypoint:'standby'};
  const stations=graph.nodes.filter(n=>n.kind==='station');
  const planned2d=[];
  stations.forEach(n=>{
    const [sx,sy]=scenePoint(graph,n.x,n.y);
    const displayName=n.label||n.code||names[n.id]||n.id;
    coordinates[n.id]=[sx,sy];
    const cssCat=cssCategoryMap[n.category]||n.category||'machine';
    if(isEbd&&t){
      const pad=document.createElement('div');
      pad.className='station factory-station ebd-tag-pad type-'+cssCat;
      pad.dataset.node=n.id;pad.dataset.category=n.category;
      pad.style.left=sx+'%';pad.style.top=sy+'%';
      pad.title='AGV 停靠點 · '+(n.code?n.code+' · ':'')+displayName+' · Tag '+n.id+' · '+(categories[n.category]||'站點');
      const code=document.createElement('b');
      const shortCode=(n.code||'').replace(/^TAG_/i,'T');
      code.textContent=shortCode||('T'+n.id);
      pad.append(code);
      pad.onclick=e=>{e.stopPropagation();if(typeof pickStationFromMap==='function')pickStationFromMap(n.id);};
      map.append(pad);
      if(stationHasEquipment(n)){
        const placed=stationEquipmentPlacement(graph,n);
        const [eqCx,eqCy]=scenePoint(graph,placed.x,placed.y);
        const sideLabel=({front:'AGV 車頭',rear:'AGV 車尾',left:'AGV 左側',right:'AGV 右側',center:'TAG 正上方'})[placed.side]||'AGV 車頭';
        planned2d.push({
          cx:eqCx,cy:eqCy,sw:placed.w*t.scale,sd:placed.h*t.scale,
          cssCat,
          label:n.category==='charging'?'充電站':(n.code||n.label||placed.modelId),
          title:(n.code||displayName)+'（'+placed.modelId+' · 位於 Tag '+n.id+' '+sideLabel+'）',
        });
      }
      return;
    }
    const card=document.createElement('div');card.className='station factory-station type-'+cssCat+(sx>90?' side-right':'');card.dataset.node=n.id;card.dataset.category=n.category;card.style.left=sx+'%';card.style.top=sy+'%';card.title=(n.code?n.code+' · ':'')+displayName+' · '+n.id+' · '+(categories[n.category]||'站點');
    const icon=document.createElement('span');icon.className='station-icon';icon.textContent=({charging:'ϟ',standby:'◎',waypoint:'◎',idle:'P',warehouse:'▤',passing:'↔',yield:'↔'}[n.category]||'▥');const label=document.createElement('b');label.textContent=n.code||displayName;const code=document.createElement('span');code.className='station-code';code.textContent=n.id;const status=document.createElement('small');status.textContent='空閒';card.append(icon,label,code,status);card.onclick=e=>{e.stopPropagation();if(typeof pickStationFromMap==='function')pickStationFromMap(n.id);};map.append(card);
  });
  if(isEbd&&planned2d.length){
    resolveIsoEquipmentOverlaps(planned2d);
    for(const it of planned2d){
      const eqBox=document.createElement('div');
      eqBox.className='ebd-equipment-2d type-'+it.cssCat;
      eqBox.style.left=(it.cx-it.sw/2)+'%';eqBox.style.top=(it.cy-it.sd/2)+'%';
      eqBox.style.width=it.sw+'%';eqBox.style.height=it.sd+'%';
      eqBox.textContent=it.label;
      eqBox.title=it.title;
      map.append(eqBox);
    }
  }
  const categoryOrder=['machine','transfer','warehouse','charging','standby','idle','passing','yield','waypoint'];
  for(const id of ['from','to']){
    const select=$(id),selected=select.value;select.replaceChildren();
    for(const category of categoryOrder){
      const groupNodes=stations.filter(n=>n.category===category);
      if(!groupNodes.length)continue;
      const group=document.createElement('optgroup');group.label=categories[category];
      groupNodes.forEach(n=>{
        const option=document.createElement('option');option.value=n.id;
        option.textContent=isEbd?((n.code?n.code+' · ':'')+(n.label||'Tag '+n.id)+'（Tag '+n.id+'）'):((n.label||n.id)+' · '+n.id);
        group.append(option);
      });
      select.append(group);
    }
    const defaultId=isEbd?(stations[id==='from'?0:Math.min(1,stations.length-1)]?.id||''):(id==='from'?'A':'B');
    select.value=stations.some(n=>n.id===selected)?selected:defaultId;
  }
  updateTaskKind();
  $('factory-count').textContent=stations.length+' 個站點 · '+graph.nodes.filter(n=>n.kind==='junction').length+' 個路徑點 · '+graph.edges.length+' 條道路'+(isEbd?'（mm 實座標）':'');
  requestAnimationFrame(declutter2dLabels);
}

const factorySvgNS='http://www.w3.org/2000/svg';
function factoryShape(tag,attributes={},content){
  const el=document.createElementNS(factorySvgNS,tag);
  for(const [name,value] of Object.entries(attributes))el.setAttribute(name,value);
  if(content!==undefined)el.textContent=content;
  return el;
}
const factoryIso=factoryShape('svg',{viewBox:'0 0 1100 620','aria-label':'等角工廠地圖'});
const isoBase=factoryShape('g'),isoRoads=factoryShape('g'),isoRoutes=factoryShape('g');
const isoStations=factoryShape('g'),isoCars=factoryShape('g');
factoryIso.append(isoBase,isoRoads,isoRoutes,isoStations,isoCars);
const isoMap=document.createElement('div');
isoMap.id='factory-iso';
isoMap.hidden=true;
isoMap.append(factoryIso);
factoryViewport.append(isoMap);
const isoNotice=document.createElement('p');
isoNotice.className='factory-iso-status';
isoNotice.hidden=true;
factoryViewport.after(isoNotice);
const isoModels=document.createElement('details');
isoModels.className='factory-models';
isoModels.hidden=true;
isoNotice.after(isoModels);

function showFactoryModels(graph=isoLatest?.rcs?.roads?.graph,eqUsage=null){
  const isEbd=Boolean(graph&&graph.units==='mm');
  const wasOpen=isoModels.open;
  isoModels.replaceChildren();
  const summary=document.createElement('summary');
  summary.textContent='查看設備模型與尺寸';
  const grid=document.createElement('div');
  grid.className='factory-model-grid';

  if(isEbd){
    const catalogById=new Map((typeof Shared3DCatalog!=='undefined'?Shared3DCatalog:[]).map(m=>[m.id,m]));
    const builtinSpriteForId=id=>({
      'AGV-001':'agv',
      'AGV-003':'roller',
      'EQP-001':'machine',
      'EQP-006':'charging',
      'EQP-007':'charging',
      'EQP-008':'electrical',
    })[id]||null;

    const addCard=(id,subtext)=>{
      const entry=catalogById.get(id);
      const builtin=builtinSpriteForId(id);
      const figure=document.createElement('figure');
      const image=document.createElement('img');
      if(builtin){
        image.dataset.equipmentModel=builtin;
        image.src=factoryModels.sprite(builtin,0,true).href;
      }else{
        const fallbackKind=id.startsWith('AGV-')?'agv':'machine';
        image.src=factoryModels.sprite(fallbackKind,0,true).href;
        if(entry?.key){
          image.dataset.equipmentModel=entry.key;
          getSharedLibrarySprite(entry.key,35).then(res=>{
            if(res&&res.href&&image.isConnected)image.src=res.href;
          });
        }
      }
      const titleText=entry?(id+' · '+entry.name):id;
      image.alt=titleText+' 3D 模型';
      const caption=document.createElement('figcaption');
      const name=document.createElement('strong');
      name.textContent=titleText;
      const dimensions=document.createElement('span');
      dimensions.textContent=subtext;
      caption.append(name,dimensions);
      figure.append(image,caption);
      grid.append(figure);
    };

    // 1. Vehicles configured on this map
    const agvGroups=new Map();
    const vehicles=(isoLatest?.vehicles?.length?isoLatest.vehicles:fleetConfig.map(c=>({vehicle_id:c.id})));
    for(const v of vehicles){
      const mid=vehicleModelId(v.vehicle_id,graph);
      const list=agvGroups.get(mid)||[];
      list.push(v.vehicle_id);
      agvGroups.set(mid,list);
    }
    for(const [mid,cars] of agvGroups){
      const builtin=builtinSpriteForId(mid);
      const spec=builtin&&factoryModels.catalog[builtin]?.dimensions?(' · '+factoryModels.catalog[builtin].dimensions):'';
      addCard(mid,'配置車輛：'+cars.join('、')+spec);
    }

    // 2. Equipment actually rendered on this map (with real .agvlayout mm dimensions)
    if(eqUsage&&eqUsage.size){
      for(const [mid,info] of eqUsage){
        const dims=[...info.sizes];
        const dimText=dims.length===1
          ? ('共 '+info.count+' 座 · '+dims[0])
          : dims.length>1
            ? ('共 '+info.count+' 座 · '+dims.slice(0,2).join('／')+(dims.length>2?' 等':'')+'（依 .agvlayout）')
            : ('共 '+info.count+' 座');
        addCard(mid,dimText);
      }
    }
  }else{
    for(const kind of ['machine','agv','charging','electrical']){
      const model=factoryModels.catalog[kind];
      const figure=document.createElement('figure');
      const image=document.createElement('img');
      image.dataset.equipmentModel=kind;
      image.src=factoryModels.sprite(kind,0,true).href;
      image.alt=model.name+'等角模型';
      const caption=document.createElement('figcaption');
      const name=document.createElement('strong');
      name.textContent=model.name;
      const dimensions=document.createElement('span');
      dimensions.textContent=model.dimensions;
      caption.append(name,dimensions);figure.append(image,caption);grid.append(figure);
    }
  }

  const note=document.createElement('p');
  note.textContent=isEbd
    ? '設備依「地圖管理」各站點設定之 3D 模型與 AGV 相對方位顯示；相鄰設備重疊時自動均分並排。'
    : '機台與機電設備寬深依照片估算。廠區點位沿用 RCS 示意座標。';
  const library=document.createElement('a');
  library.href='#models';
  library.textContent='開啟 3D 設備模型庫';
  library.className='factory-model-library';
  isoModels.append(summary,grid,note,library);
  isoModels.open=wasOpen;
}

function updateFactoryModel(image,kind,x,y,yaw=0,scale=1){
  const sprite=factoryModels.sprite(kind,yaw);
  image.setAttribute('x',x-sprite.anchorX*scale);
  image.setAttribute('y',y-sprite.anchorY*scale);
  image.setAttribute('width',sprite.width*scale);
  image.setAttribute('height',sprite.height*scale);
  image.setAttribute('href',sprite.href);
  image.dataset.modelSource=sprite.source||'simulab';
}

function rotateScene(x,y){
  if(!isoAngleDeg)return [x,y];
  const rad=isoAngleDeg*Math.PI/180,c=Math.cos(rad),s=Math.sin(rad);
  const dx=x-50,dy=y-50;
  return [50+dx*c-dy*s,50+dx*s+dy*c];
}
function isoAngleRad(){return isoAngleDeg*Math.PI/180;}
function projectFactory(x,y,height=0){
  const [rx,ry]=rotateScene(x,y);
  const syBase=2.32*rx+2.18*ry;
  const syCenter=225;
  const zScale=Math.max(0.35,1.35-0.35*isoPitch);
  return [535+5*rx-4.1*ry,95+syCenter+(syBase-syCenter)*isoPitch-height*zScale];
}
function isoPolygon(points,attributes){
  return factoryShape('polygon',{points:points.map(point=>projectFactory(...point).join(',')).join(' '),...attributes});
}
function isoRect(x,y,width,depth,height){
  return [[x,y,height],[x+width,y,height],[x+width,y+depth,height],[x,y+depth,height]];
}
function isoFrontEdges(corners){
  const edges=[[corners[0],corners[1]],[corners[1],corners[2]],[corners[2],corners[3]],[corners[3],corners[0]]];
  return edges
    .map(([u,v])=>{
      const [mx,my]=projectFactory((u[0]+v[0])/2,(u[1]+v[1])/2,0);
      return {u,v,mx,my};
    })
    .sort((p,q)=>p.my-q.my)
    .slice(2);
}
function isoBlock(x,y,width,depth,height,color){
  const top=isoRect(x-width/2,y-depth/2,width,depth,height);
  const floor=([px,py])=>[px,py,0];
  const sides=isoFrontEdges(top).map((edge,idx)=>
    isoPolygon([edge.u,edge.v,floor(edge.v),floor(edge.u)],{fill:color,filter:idx===0?'brightness(.74)':'brightness(.86)'})
  );
  return [...sides,isoPolygon(top,{fill:color})];
}
function isoLabel(x,y,text,className,attributes={}){
  return factoryShape('text',{x,y,class:className,'text-anchor':'middle',...attributes},text);
}
const isoPoints=new Map(),isoEdges=new Map(),isoStops=new Map(),isoVehicles=new Map();
let isoGraphKey='',isoLatest=null;

function isoEqp004(cx,cy,sw,sd,height,labelText){
  // Parametric EQP-004 (guarded transfer cell) sized to exact .agvlayout w x h footprint, supports 360° camera rotation.
  const base=height*0.35,cap=height*0.79;
  const group=factoryShape('g',{class:'iso-equipment iso-eqp004'});
  const x0=cx-sw/2,y0=cy-sd/2,x1=cx+sw/2,y1=cy+sd/2;
  const p=(x,y,z)=>projectFactory(x,y,z);
  const poly=(pts,attrs)=>factoryShape('polygon',{points:pts.map(pt=>p(...pt).join(',')).join(' '),...attrs});
  const baseCorners=isoRect(x0,y0,sw,sd,base);
  const frontBase=isoFrontEdges(baseCorners);
  // 1. Base cabinet (0 -> base)
  frontBase.forEach((e,i)=>{
    group.append(poly([e.u,e.v,[e.v[0],e.v[1],0],[e.u[0],e.u[1],0]],{fill:i===0?'#a9b8af':'#c4d1c7',stroke:'#55685f','stroke-width':0.6}));
  });
  group.append(poly(baseCorners,{fill:'#dfe7df',stroke:'#55685f','stroke-width':0.6}));
  // 2. Warm interior mechanism behind glazing
  const ix0=x0+sw*0.28,iy0=y0+sd*0.24,iw=sw*0.44,id=sd*0.46,iz1=height*0.62;
  const innerTop=isoRect(ix0,iy0,iw,id,iz1);
  isoFrontEdges(innerTop).forEach((e,i)=>{
    group.append(poly([e.u,e.v,[e.v[0],e.v[1],base],[e.u[0],e.u[1],base]],{fill:i===0?'#8d7d34':'#b4a045',stroke:'#5d5220','stroke-width':0.4}));
  });
  group.append(poly(innerTop,{fill:'#d6c062',stroke:'#5d5220','stroke-width':0.4}));
  // 3. Protective glazing enclosure (base -> cap)
  const capCorners=isoRect(x0,y0,sw,sd,cap);
  isoFrontEdges(capCorners).forEach((e,i)=>{
    group.append(poly([e.u,e.v,[e.v[0],e.v[1],base],[e.u[0],e.u[1],base]],{fill:i===0?'#79a8b5':'#9cc6d1','fill-opacity':i===0?'0.34':'0.36'}));
  });
  // 4. Aluminum extrusion frame beams
  const corners=[[x0,y0],[x1,y0],[x1,y1],[x0,y1]];
  const segments=[];
  for(let i=0;i<4;i++){
    const [u,v]=corners[i],[nu,nv]=corners[(i+1)%4];
    segments.push([[u,v,base],[u,v,height]]);
    for(const z of [base,cap,height])segments.push([[u,v,z],[nu,nv,z]]);
  }
  segments.push([[cx,y0,height],[cx,y1,height]]);
  const d=segments.map(([a,b])=>`M${p(...a).join(' ')}L${p(...b).join(' ')}`).join('');
  group.append(
    factoryShape('path',{d,fill:'none',stroke:'#65756c','stroke-width':1.9,'stroke-linecap':'round'}),
    factoryShape('path',{d,fill:'none',stroke:'#e6ebe1','stroke-width':0.95,'stroke-linecap':'round'}),
  );
  // 5. Status beacon & label
  const [bx,by]=p(x0+sw*0.75,y0+sd*0.75,cap);
  group.append(
    factoryShape('rect',{x:bx-2.5,y:by-4,width:5,height:6,fill:'#3d5149',rx:0.8}),
    factoryShape('rect',{x:bx-1.5,y:by-3,width:3,height:3.2,fill:'#42c97a'}),
  );
  if(labelText){
    const [lx,ly]=p(cx,cy,height);
    group.append(isoLabel(lx,ly-4,labelText,'iso-junction-label'));
  }
  return group;
}
function isoOven(cx,cy,sw,sd,height,stacked,labelText){
  // Parametric EQP-002 (cabinet oven) & EQP-003 (stacked dual-PORT oven) with 360° rotation support.
  const group=factoryShape('g',{class:'iso-equipment '+(stacked?'iso-eqp003':'iso-eqp002')});
  const x0=cx-sw/2,y0=cy-sd/2;
  const p=(x,y,z)=>projectFactory(x,y,z);
  const poly=(pts,attrs)=>factoryShape('polygon',{points:pts.map(pt=>p(...pt).join(',')).join(' '),...attrs});
  const top=isoRect(x0,y0,sw,sd,height);
  const front=isoFrontEdges(top);
  // Oven cabinet body (steel blue-gray for EQP-002, taller warm-steel for EQP-003)
  const fills=stacked?['#788996','#95a7b4','#c5d1d9']:['#7f9289','#9cb0a6','#cbd8d1'];
  front.forEach((e,i)=>{
    group.append(poly([e.u,e.v,[e.v[0],e.v[1],0],[e.u[0],e.u[1],0]],{fill:fills[i],stroke:'#3e4f49','stroke-width':0.7}));
    // Draw glowing oven port window(s) on the wider front face
    const segLen=Math.hypot(e.v[0]-e.u[0],e.v[1]-e.u[1]);
    if(segLen>=Math.min(sw,sd)*0.85){
      const lerpPt=(a,b,t,z)=>[a[0]+(b[0]-a[0])*t,a[1]+(b[1]-a[1])*t,z];
      const tiers=stacked?[[0.16,0.44],[0.54,0.82]]:[[0.22,0.72]];
      for(const [z0,z1] of tiers){
        group.append(poly([
          lerpPt(e.u,e.v,0.16,height*z1),lerpPt(e.u,e.v,0.84,height*z1),
          lerpPt(e.u,e.v,0.84,height*z0),lerpPt(e.u,e.v,0.16,height*z0)
        ],{fill:'#273640',stroke:'#d4a23c','stroke-width':0.7}));
        group.append(poly([
          lerpPt(e.u,e.v,0.22,height*(z1-0.06)),lerpPt(e.u,e.v,0.78,height*(z1-0.06)),
          lerpPt(e.u,e.v,0.78,height*(z0+0.06)),lerpPt(e.u,e.v,0.22,height*(z0+0.06))
        ],{fill:stacked?'#e39a3b':'#d98b34','fill-opacity':'0.55'}));
      }
    }
  });
  group.append(poly(top,{fill:fills[2],stroke:'#3e4f49','stroke-width':0.7}));
  // Exhaust hood & status beacon on roof
  const hood=isoRect(cx-sw*0.26,cy-sd*0.26,sw*0.52,sd*0.52,height+height*0.1);
  isoFrontEdges(hood).forEach((e,i)=>{
    group.append(poly([e.u,e.v,[e.v[0],e.v[1],height],[e.u[0],e.u[1],height]],{fill:i===0?'#596970':'#73858d',stroke:'#36454b','stroke-width':0.5}));
  });
  group.append(poly(hood,{fill:'#9cb0b8',stroke:'#36454b','stroke-width':0.5}));
  const [bx,by]=p(x0+sw*0.8,y0+sd*0.2,height);
  group.append(factoryShape('circle',{cx:bx,cy:by-3,r:2.2,fill:'#f2a638',stroke:'#3d4b46','stroke-width':0.6}));
  if(labelText){
    const [lx,ly]=p(cx,cy,height+height*0.1);
    group.append(isoLabel(lx,ly-4,labelText,'iso-junction-label'));
  }
  return group;
}
function isoElevator(cx,cy,sw,sd,height,labelText){
  // Parametric EQP-005 (elevator dock shaft with carrier platform).
  const group=factoryShape('g',{class:'iso-equipment iso-eqp005'});
  const x0=cx-sw/2,y0=cy-sd/2,x1=cx+sw/2,y1=cy+sd/2;
  const p=(x,y,z)=>projectFactory(x,y,z);
  const poly=(pts,attrs)=>factoryShape('polygon',{points:pts.map(pt=>p(...pt).join(',')).join(' '),...attrs});
  const platZ=height*0.18;
  const plat=isoRect(x0+sw*0.08,y0+sd*0.08,sw*0.84,sd*0.84,platZ);
  group.append(poly(plat,{fill:'#b999d6',stroke:'#5d4575','stroke-width':0.7}));
  const corners=[[x0,y0],[x1,y0],[x1,y1],[x0,y1]];
  const segs=[];
  for(let i=0;i<4;i++){
    const [u,v]=corners[i],[nu,nv]=corners[(i+1)%4];
    segs.push([[u,v,0],[u,v,height]],[[u,v,height],[nu,nv,height]],[[u,v,height*0.5],[nu,nv,height*0.5]]);
  }
  const d=segs.map(([a,b])=>`M${p(...a).join(' ')}L${p(...b).join(' ')}`).join('');
  group.append(
    factoryShape('path',{d,fill:'none',stroke:'#4c606a','stroke-width':2.1,'stroke-linecap':'round'}),
    factoryShape('path',{d,fill:'none',stroke:'#cfdbe0','stroke-width':1,'stroke-linecap':'round'}),
  );
  if(labelText){
    const [lx,ly]=p(cx,cy,height);
    group.append(isoLabel(lx,ly-4,labelText,'iso-junction-label'));
  }
  return group;
}
let sharedLibraryModulePromise=null;
const sharedLibraryViewerCache=new Map();
const sharedLibrarySpriteCache=new Map();
function getSharedLibrarySprite(key,angleDeg){
  const norm=((Math.round(angleDeg/15)*15)%360+360)%360;
  const cacheKey=key+'@'+norm;
  if(sharedLibrarySpriteCache.has(cacheKey))return Promise.resolve(sharedLibrarySpriteCache.get(cacheKey));
  if(isoDraggingOrbit){
    // While actively orbiting, reuse the nearest already-cached sprite angle to stay 60fps;
    // pointerup triggers a final crisp render at the exact angle.
    let best=null,bestDiff=999;
    for(const [k,val] of sharedLibrarySpriteCache){
      if(!k.startsWith(key+'@'))continue;
      const a=Number(k.slice(key.length+1));
      const diff=Math.min(Math.abs(a-norm),360-Math.abs(a-norm));
      if(diff<bestDiff){bestDiff=diff;best=val;}
    }
    if(best)return Promise.resolve(best);
  }
  if(!sharedLibraryModulePromise){
    sharedLibraryModulePromise=import('/assets/shared-library/uph-r3.mjs').catch(()=>null);
  }
  return sharedLibraryModulePromise.then(mod=>{
    if(!mod||typeof mod.createViewer!=='function')return null;
    let viewer=sharedLibraryViewerCache.get(key);
    if(!viewer){
      try{viewer=mod.createViewer(key);}catch{return null;}
      sharedLibraryViewerCache.set(key,viewer);
    }
    const off=document.createElement('canvas');
    viewer.drawPreview(off,{angle:norm,zoom:1.0,pose:'stowed'});
    // Strip the preview-only #e0eae3/#bdcdc2 floor diamond and tight-crop to the 3D model.
    const ctx=off.getContext('2d');
    const w=off.width,h=off.height;
    const img=ctx.getImageData(0,0,w,h);
    const d=img.data;
    let minX=w,minY=h,maxX=0,maxY=0;
    for(let y=0;y<h;y++){
      for(let x=0;x<w;x++){
        const i=(y*w+x)*4;
        if(d[i+3]===0)continue;
        const r=d[i],g=d[i+1],b=d[i+2];
        const isPad=(Math.abs(r-224)<=14&&Math.abs(g-234)<=14&&Math.abs(b-227)<=14)
          ||(Math.abs(r-189)<=14&&Math.abs(g-205)<=14&&Math.abs(b-194)<=14);
        if(isPad){d[i+3]=0;continue;}
        if(x<minX)minX=x;
        if(x>maxX)maxX=x;
        if(y<minY)minY=y;
        if(y>maxY)maxY=y;
      }
    }
    let href,aspect=1;
    if(maxX>minX&&maxY>minY){
      ctx.putImageData(img,0,0);
      const cw=maxX-minX+1,ch=maxY-minY+1;
      const crop=document.createElement('canvas');
      crop.width=cw;crop.height=ch;
      crop.getContext('2d').drawImage(off,minX,minY,cw,ch,0,0,cw,ch);
      href=crop.toDataURL('image/png');
      aspect=cw/ch;
    }else{
      href=off.toDataURL('image/png');
      aspect=w/h;
    }
    const result={href,aspect};
    sharedLibrarySpriteCache.set(cacheKey,result);
    return result;
  }).catch(()=>null);
}
function isoFootprintWidthPx(cx,cy,sw,sd){
  const corners=isoRect(cx-sw/2,cy-sd/2,sw,sd,0).map(pt=>projectFactory(...pt));
  const xs=corners.map(c=>c[0]);
  return Math.max(12,Math.max(...xs)-Math.min(...xs));
}
function resolveIsoEquipmentOverlaps(items){
  const n=items.length;
  if(n<2)return items;
  const gap=0.25;
  const overlaps=(a,b)=>
    Math.abs(a.cx-b.cx)<(a.sw+b.sw)/2+gap
    &&Math.abs(a.cy-b.cy)<(a.sd+b.sd)/2+gap;
  const visited=new Array(n).fill(false);
  for(let i=0;i<n;i++){
    if(visited[i])continue;
    const cluster=[];
    const queue=[i];
    visited[i]=true;
    while(queue.length){
      const cur=queue.shift();
      cluster.push(items[cur]);
      for(let j=0;j<n;j++){
        if(!visited[j]&&overlaps(items[cur],items[j])){
          visited[j]=true;
          queue.push(j);
        }
      }
    }
    if(cluster.length<2)continue;
    const minCx=Math.min(...cluster.map(it=>it.cx)),maxCx=Math.max(...cluster.map(it=>it.cx));
    const minCy=Math.min(...cluster.map(it=>it.cy)),maxCy=Math.max(...cluster.map(it=>it.cy));
    const minX=Math.min(...cluster.map(it=>it.cx-it.sw/2));
    const maxX=Math.max(...cluster.map(it=>it.cx+it.sw/2));
    const minY=Math.min(...cluster.map(it=>it.cy-it.sd/2));
    const maxY=Math.max(...cluster.map(it=>it.cy+it.sd/2));
    const count=cluster.length;
    if((maxCx-minCx)>=(maxCy-minCy)){
      cluster.sort((a,b)=>a.cx-b.cx);
      const totalW=Math.max(count*0.6+gap*(count-1),maxX-minX);
      const slotW=Math.max(0.6,(totalW-gap*(count-1))/count);
      const avgSd=cluster.reduce((acc,it)=>acc+it.sd,0)/count;
      cluster.forEach((it,idx)=>{
        it.sw=slotW;
        it.sd=avgSd;
        it.cx=minX+slotW/2+idx*(slotW+gap);
      });
    }else{
      cluster.sort((a,b)=>a.cy-b.cy);
      const totalD=Math.max(count*0.6+gap*(count-1),maxY-minY);
      const slotD=Math.max(0.6,(totalD-gap*(count-1))/count);
      const avgSw=cluster.reduce((acc,it)=>acc+it.sw,0)/count;
      cluster.forEach((it,idx)=>{
        it.sd=slotD;
        it.sw=avgSw;
        it.cy=minY+slotD/2+idx*(slotD+gap);
      });
    }
  }
  return items;
}
function renderIsoEquipmentModel(modelId,cx,cy,sw,sd,modelScale,labelText,faceYaw,titleText,physH){
  const [px,py]=projectFactory(cx,cy);
  const groundW=isoFootprintWidthPx(cx,cy,sw,sd);
  const spriteKind=({ 'EQP-006':'charging', 'EQP-007':'charging', 'EQP-001':'machine', 'EQP-008':'electrical' })[modelId];
  let el;
  if(spriteKind){
    el=factoryShape('g',{class:'iso-equipment'+(spriteKind==='charging'?' iso-charger':'')});
    const isUph=modelId==='EQP-007';
    el.append(isoPolygon(isoRect(cx-sw/2,cy-sd/2,sw,sd,0),{
      fill:isUph?'#ddecf7':spriteKind==='charging'?'#eee2f5':'#dce8df',
      stroke:isUph?'#4b7ea6':spriteKind==='charging'?'#8e74ad':'#7a9488','stroke-width':1
    }));
    const image=factoryShape('image',{'data-equipment-model':spriteKind});
    const baseScale=modelScale*(spriteKind==='charging'?1.12:1);
    const rawSprite=factoryModels.sprite(spriteKind,faceYaw);
    const fittedScale=Math.min(baseScale,(groundW*0.96)/Math.max(1,rawSprite.width));
    updateFactoryModel(image,spriteKind,px,py,faceYaw,fittedScale);
    el.append(image);
    if(labelText)el.append(isoLabel(px,py-Math.max(22,40*fittedScale),labelText,'iso-junction-label'));
  }else if(modelId==='EQP-002'){
    el=isoOven(cx,cy,sw,sd,(physH||2.6)*30*modelScale,false,labelText);
  }else if(modelId==='EQP-003'){
    el=isoOven(cx,cy,sw,sd,(physH||3.3)*30*modelScale,true,labelText);
  }else if(modelId==='EQP-004'||!modelId){
    el=isoEqp004(cx,cy,sw,sd,(physH||2.45)*30*modelScale,labelText);
  }else if(modelId==='EQP-005'){
    el=isoElevator(cx,cy,sw,sd,(physH||3.4)*30*modelScale,labelText);
  }else{
    const catalogEntry=(typeof Shared3DCatalog!=='undefined')&&Shared3DCatalog.find(m=>m.id===modelId);
    if(catalogEntry&&catalogEntry.key){
      el=factoryShape('g',{class:'iso-equipment iso-shared-model','data-model-id':modelId});
      el.append(isoPolygon(isoRect(cx-sw/2,cy-sd/2,sw,sd,0),{
        fill:'#dce8df',stroke:'#6d877a','stroke-width':1
      }));
      const fallback=isoEqp004(cx,cy,sw,sd,(physH||2.45)*30*modelScale,'');
      el.append(fallback);
      const image=factoryShape('image',{'data-equipment-model':catalogEntry.key,'data-model-source':'shared-library'});
      const baseSpan=Math.max(18*modelScale,Math.min(72*modelScale,(sw+sd)*5.2));
      const maxW=groundW*0.96;
      const initW=Math.min(Math.max(baseSpan*1.45,38*modelScale)*0.75,maxW);
      const initH=initW/0.75;
      image.setAttribute('x',px-initW/2);
      image.setAttribute('y',py-initH*0.86);
      image.setAttribute('width',initW);
      image.setAttribute('height',initH);
      image.setAttribute('preserveAspectRatio','xMidYMax meet');
      el.append(image);
      const labelEl=labelText?isoLabel(px,py-initH*0.92,labelText,'iso-junction-label'):null;
      if(labelEl)el.append(labelEl);
      const angleDeg=(faceYaw*180/Math.PI)+(typeof isoAngleDeg==='number'?isoAngleDeg:0);
      getSharedLibrarySprite(catalogEntry.key,angleDeg).then(res=>{
        if(!res||!res.href||!image.isConnected)return;
        const aspect=Math.max(0.25,res.aspect||0.75);
        const targetH=Math.max(baseSpan*1.45,38*modelScale);
        const w=Math.min(targetH*aspect,maxW);
        const h=w/aspect;
        image.setAttribute('x',px-w/2);
        image.setAttribute('y',py-h*0.86);
        image.setAttribute('width',w);
        image.setAttribute('height',h);
        image.setAttribute('href',res.href);
        if(labelEl)labelEl.setAttribute('y',py-h*0.92);
        fallback.remove();
      });
    }else{
      el=isoEqp004(cx,cy,sw,sd,(physH||2.45)*30*modelScale,labelText);
    }
  }
  if(titleText)el.prepend(factoryShape('title',{},titleText));
  return {depth:py,el};
}
function placementCollidesWithRoad(graph,placed,selfId){
  return (graph.nodes||[]).some(other=>
    other.id!==selfId
    &&Math.abs(other.x-placed.x)<placed.w/2+260
    &&Math.abs(other.y-placed.y)<placed.h/2+260
  );
}
function equipmentBelongsToStation(graph,node,eq){
  const code=(eq.code||eq.name||'').trim();
  if(node.code&&code&&node.code.toLowerCase()===code.toLowerCase())return true;
  const [ux,uy]=stationFrontVector(graph,node);
  const ex=eq.x+eq.w/2,ey=eq.y+eq.h/2;
  const dx=ex-node.x,dy=ey-node.y;
  const along=dx*ux+dy*uy;
  const across=Math.abs(-dx*uy+dy*ux);
  const halfAlong=(Math.abs(ux)*eq.w+Math.abs(uy)*eq.h)/2;
  const halfAcross=(Math.abs(uy)*eq.w+Math.abs(ux)*eq.h)/2;
  return along>200&&along<2600+halfAlong&&across<=halfAcross+140;
}
function stationHasNearbyEquipment(graph,node){
  return (graph.equipment||[]).some(eq=>equipmentBelongsToStation(graph,node,eq));
}
function buildFactoryIso(graph){
  isoPoints.clear();isoEdges.clear();isoStops.clear();isoVehicles.clear();
  isoBase.replaceChildren();isoRoads.replaceChildren();isoStations.replaceChildren();isoCars.replaceChildren();
  const isEbd=graph.units==='mm';
  const floor=isoRect(0,0,100,100,0);
  isoFrontEdges(floor).forEach((e,i)=>{
    isoBase.append(isoPolygon([e.u,e.v,[e.v[0],e.v[1],-11],[e.u[0],e.u[1],-11]],{fill:i===0?'#bac9bd':'#cdd8cb'}));
  });
  isoBase.append(isoPolygon(floor,{fill:'#f6f8f1',stroke:'#b6c8ba','stroke-width':2}));
  if(!isEbd){
    for(const [x,y,width,depth,label,fill] of [
      [5,1,79,17,'生產／加工區','#e1e9f1'],
      [86,20,13,61,'充電區','#eee2f5'],
      [5,87,38,12,'待命區','#deecdc'],
      [46,87,39,12,'空閒停車區','#e1eef5'],
    ]){
      isoBase.append(isoPolygon(isoRect(x,y,width,depth,0),{fill,stroke:'#aabbb1','stroke-dasharray':'5 4'}));
      isoBase.append(isoLabel(...projectFactory(x+width/2,y+depth*.8),label,'iso-zone-label'));
    }
  }
  const projectedNodes=graph.nodes.map(node=>{
    const [sx,sy]=scenePoint(graph,node.x,node.y);
    const enriched={...node,sx,sy};
    isoPoints.set(node.id,enriched);
    return enriched;
  });
  for(const edge of graph.edges){
    const from=isoPoints.get(edge.from),to=isoPoints.get(edge.to);
    if(!from||!to)continue;
    const [x1,y1]=projectFactory(from.sx,from.sy),[x2,y2]=projectFactory(to.sx,to.sy);
    const road=factoryShape('path',{d:`M${x1} ${y1}L${x2} ${y2}`,class:'iso-road'});
    isoRoads.append(road);
    isoEdges.set(edge.id,road);
    if(!edge.bidirectional){
      const x=(x1+x2)/2,y=(y1+y2)/2,angle=Math.atan2(y2-y1,x2-x1)*180/Math.PI;
      isoRoads.append(factoryShape('path',{d:'M-4 -4 L5 0 L-4 4 Z',fill:'#526e60',transform:`translate(${x} ${y}) rotate(${angle})`}));
    }
  }
  const styles={warehouse:['#9a9e86',12],standby:['#8caf8d',5],waypoint:['#8caf8d',4],idle:['#81a9bc',5],passing:['#a6b6a8',3],yield:['#a6b6a8',3]};
  const denseJunctions=projectedNodes.filter(n=>n.kind==='junction').length>35;
  const depth=node=>projectFactory(node.sx,node.sy)[1];
  const t=getSceneTransform(graph);
  const modelScale=t?.modelScale??1;
  if(isEbd&&t){
    const plannedEquipment=[];
    const eqUsage=new Map();
    const recordEqUsage=(modelId,wMm,hMm)=>{
      const entry=eqUsage.get(modelId)||{count:0,sizes:new Set()};
      entry.count+=1;
      if(Number.isFinite(wMm)&&Number.isFinite(hMm)&&wMm>0&&hMm>0){
        entry.sizes.add(Math.round(wMm)+'×'+Math.round(hMm)+' mm');
      }
      eqUsage.set(modelId,entry);
    };
    for(const node of [...projectedNodes].sort((a,b)=>depth(a)-depth(b))){
      const [x,y]=projectFactory(node.sx,node.sy);
      if(node.kind==='junction'){
        if(denseJunctions){
          const dot=factoryShape('circle',{cx:x,cy:y,r:2,fill:'#fdfef9',stroke:'#607a6e'});
          dot.append(factoryShape('title',{},'Tag '+node.id));
          isoStations.append(dot);
        }else{
          isoStations.append(factoryShape('circle',{cx:x,cy:y,r:3,fill:'#fdfef9',stroke:'#607a6e'}),isoLabel(x,y+11,node.id,'iso-junction-label'));
        }
        continue;
      }
      // Tag point = AGV docking pad on the floor (unobstructed so AGV parks cleanly on top).
      const station=factoryShape('g',{class:'iso-station','data-iso-station':node.id});
      const displayLabel=node.code||('T'+node.id);
      const title=factoryShape('title',{},'AGV 停靠點 · '+(node.code?node.code+' · ':'')+(node.label||'Tag '+node.id));
      station.append(
        title,
        factoryShape('ellipse',{cx:x,cy:y,rx:18*modelScale,ry:8*modelScale,class:'iso-station-outline ebd-dock-pad'}),
        factoryShape('circle',{cx:x,cy:y,r:2.6,fill:'#266549',stroke:'#f7faf4','stroke-width':1}),
        isoLabel(x,y+11*modelScale+5,displayLabel,'iso-station-label ebd-tag-label')
      );
      isoStops.set(node.id,{station,title});
      station.addEventListener('click',e=>{e.stopPropagation();if(typeof pickStationFromMap==='function')pickStationFromMap(node.id);});
      isoStations.append(station);

      // Place equipment exclusively from Map Management station settings (Plan A: no .agvlayout duplication).
      if(stationHasEquipment(node)){
        const placed=stationEquipmentPlacement(graph,node);
        const [eqSx,eqSy]=scenePoint(graph,placed.x,placed.y);
        const modelId=placed.modelId;
        const sideLabel=({front:'AGV 車頭',rear:'AGV 車尾',left:'AGV 左側',right:'AGV 右側',center:'TAG 正上方'})[placed.side]||'AGV 車頭';
        const faceTurns=placed.side==='center'
          ? Math.round(Math.atan2(-placed.uy,placed.ux)/(Math.PI/2))
          : Math.round(Math.atan2(placed.py,-placed.px)/(Math.PI/2));
        const faceYaw=((faceTurns+4)%4)*(Math.PI/2)+isoAngleRad();
        const label=node.category==='charging'?'充電站':(node.code||modelId);
        const physH=modelId==='EQP-003'?3.2:modelId==='EQP-005'?3.4:modelId==='EQP-009'?2.2:undefined;
        const title=(node.code||node.label||'設備')+'（'+modelId+' · 位於 Tag '+node.id+' '+sideLabel+'）';
        recordEqUsage(modelId,placed.w,placed.h);
        plannedEquipment.push({modelId,cx:eqSx,cy:eqSy,sw:placed.w*t.scale,sd:placed.h*t.scale,label,faceYaw,title,physH});
      }
    }
    resolveIsoEquipmentOverlaps(plannedEquipment);
    const drawQueue=plannedEquipment.map(it=>
      renderIsoEquipmentModel(it.modelId,it.cx,it.cy,it.sw,it.sd,modelScale,it.label,it.faceYaw,it.title,it.physH)
    );
    for(const item of drawQueue.sort((a,b)=>a.depth-b.depth))isoStations.append(item.el);
    showFactoryModels(graph,eqUsage);
    return;
  }
  for(const node of [...projectedNodes].sort((a,b)=>depth(a)-depth(b))){
    const [x,y]=projectFactory(node.sx,node.sy);
    if(node.kind==='junction'){
      if(denseJunctions){
        const dot=factoryShape('circle',{cx:x,cy:y,r:2,fill:'#fdfef9',stroke:'#607a6e'});
        dot.append(factoryShape('title',{},'Tag '+node.id));
        isoStations.append(dot);
      }else{
        isoStations.append(factoryShape('circle',{cx:x,cy:y,r:3,fill:'#fdfef9',stroke:'#607a6e'}),isoLabel(x,y+13,node.id,'iso-junction-label'));
      }
      continue;
    }
    const station=factoryShape('g',{class:'iso-station','data-iso-station':node.id});
    const displayLabel=node.code||node.id;
    const title=factoryShape('title',{},(node.code?node.code+' · ':'')+(node.label||node.id));
    station.append(title,factoryShape('ellipse',{cx:x,cy:y,rx:23,ry:10,class:'iso-station-outline'}));
    const kind=Object.keys(factoryModels.catalog).find(key=>factoryModels.catalog[key].stations?.includes(node.id));
    if(kind){
      const image=factoryShape('image',{'data-equipment-model':kind});
      updateFactoryModel(image,kind,x-8,y-12);
      station.append(image,isoLabel(x,y+10,displayLabel,'iso-station-label'));
    }else{
      const [color,height]=styles[node.category]||styles.passing;
      station.append(...isoBlock(node.sx,node.sy,4.5,4.2,height,color),isoLabel(x,y-height-8,displayLabel,'iso-station-label'));
    }
    isoStops.set(node.id,{station,title});
    isoStations.append(station);
  }
  showFactoryModels(graph,null);
}

function vehicleModelId(vehicleId,graph){
  const configured=graph?.sim_models?.[vehicleId];
  if(configured)return configured;
  return vehicleId==='CT-SIM-02'?'AGV-003':'AGV-001';
}
function vehicleModelKind(vehicleId,graph){
  const mid=vehicleModelId(vehicleId,graph);
  if(mid==='AGV-001')return 'agv';
  if(mid==='AGV-003')return 'roller';
  return mid;
}
function updateIsoVehicleSprite(marker,kind,yaw,scale){
  if(kind==='agv'||kind==='roller'){
    updateFactoryModel(marker.body,kind,0,0,yaw,scale);
    return;
  }
  const entry=(typeof Shared3DCatalog!=='undefined')&&Shared3DCatalog.find(m=>m.id===kind);
  if(!entry?.key){
    updateFactoryModel(marker.body,'agv',0,0,yaw,scale);
    return;
  }
  const deg=((yaw*180/Math.PI)%360+360)%360;
  const spriteH=52*scale;
  marker.body.dataset.equipmentModel=entry.key;
  marker.body.dataset.modelSource='shared-library';
  getSharedLibrarySprite(entry.key,deg).then(res=>{
    if(!res||!res.href||!marker.body.isConnected||marker.kind!==kind)return;
    const w=spriteH*res.aspect;
    marker.body.setAttribute('x',-w/2);
    marker.body.setAttribute('y',-spriteH*0.85);
    marker.body.setAttribute('width',w);
    marker.body.setAttribute('height',spriteH);
    marker.body.setAttribute('href',res.href);
  });
}
function factoryIsoCar(vehicle,graph){
  const id=vehicle.vehicle_id;
  let marker=isoVehicles.get(id);
  if(marker)return marker;
  const kind=vehicleModelKind(id,graph);
  const color=fleetConfig.find(car=>car.id===id)?.color||'#326750';
  const group=factoryShape('g',{tabindex:0,role:'button','data-iso-vehicle':id,class:'iso-vehicle',style:'--iso-car-color:'+color});
  const title=factoryShape('title');
  const body=factoryShape('image',{'data-equipment-model':kind});
  const height=factoryModels.catalog[kind]?.label||62;
  const label=isoLabel(0,-height,id.replace('CT-SIM-','CT-'),'iso-car-label');
  const battery=isoLabel(0,-height+13,'','iso-car-battery');
  const ring=factoryShape('ellipse',{cx:0,cy:0,rx:24,ry:11,class:'iso-car-ring'});
  const safetyRing=factoryShape('ellipse',{cx:0,cy:0,rx:42,ry:20,class:'iso-safety-ring',visibility:'hidden'});
  group.append(title,factoryShape('rect',{x:-22,y:-68,width:44,height:76,fill:'transparent'}),
    safetyRing,ring,body,label,battery);
  group.addEventListener('click',()=>observe(id));
  group.addEventListener('keydown',event=>{
    if(event.key==='Enter'||event.key===' '){event.preventDefault();observe(id);}
  });
  marker={group,title,battery,label,ring,safetyRing,body,kind,yaw:-1,scale:1};
  updateIsoVehicleSprite(marker,kind,0,1);
  isoVehicles.set(id,marker);
  isoCars.append(group);
  return marker;
}

function renderFactoryIso(state){
  if(factoryView!=='3d')return;
  const graph=state?.rcs?.roads?.graph;
  if(!graph){
    isoMap.classList.add('iso-stale');
    isoNotice.textContent=isoLatest?'RCS 未連線 · 顯示最後收到的地圖與車況':'等待 RCS 路網與車況';
    return;
  }
  isoLatest=state;
  isoMap.classList.remove('iso-stale');
  const key=JSON.stringify(graph);
  if(key!==isoGraphKey){buildFactoryIso(graph);isoGraphKey=key;}
  const vehicles=state.vehicles||[];
  const leases=state.rcs.roads.reservations||[];
  const reservedEdges=new Map();
  for(const lease of leases){
    const color=fleetConfig.find(car=>car.id===lease.vehicle_id)?.color||'#a97429';
    lease.path.slice(1).forEach((node,index)=>reservedEdges.set([lease.path[index],node].sort().join('--'),color));
  }
  for(const [id,road] of isoEdges){
    const color=reservedEdges.get(id);
    road.style.setProperty('--iso-road-color',color||'');
    road.classList.toggle('reserved',!!color);
  }
  for(const item of state.rcs.stations?.stations||[]){
    const marker=isoStops.get(item.node);
    if(!marker)continue;
    const occupied=item.occupants.length>0,reserved=item.reservations.length>0;
    marker.station.classList.toggle('occupied',occupied);
    marker.station.classList.toggle('reserved',reserved);
    marker.title.textContent=(isoPoints.get(item.node).label||item.node)+' · '+item.node+
      (occupied?' · 占用 '+item.occupants.map(car=>car.vehicle_id).join('、'):'')+
      (reserved?' · 預留 '+item.reservations.map(lease=>lease.vehicle_id).join('、'):'');
  }
  isoRoutes.replaceChildren();
  for(const vehicle of vehicles){
    if(!vehicle.online||!vehicle.active||vehicle.route_path?.length<2)continue;
    const points=vehicle.route_path?.map(id=>isoPoints.get(id)).filter(Boolean)||[];
    if(points.length<2)continue;
    const color=fleetConfig.find(car=>car.id===vehicle.vehicle_id)?.color||'#326750';
    isoRoutes.append(factoryShape('polyline',{points:points.map(node=>projectFactory(node.sx,node.sy).join(',')).join(' '),
      stroke:color,class:'iso-active-route'}));
  }
  const visible=new Set();
  const modelScale=currentIsoModelScale(graph);
  const labelHeight=factoryModels.catalog.agv.label;
  for(const vehicle of vehicles){
    if(!Number.isFinite(vehicle.x)||!Number.isFinite(vehicle.y))continue;
    visible.add(vehicle.vehicle_id);
    const marker=factoryIsoCar(vehicle,graph);
    const {group,title,battery,label,ring,safetyRing}=marker;
    if(safetyRing){
      if(showSafetyRings&&graph.units==='mm'&&vehicle.online){
        const tr=getSceneTransform(graph);
        const rUnits=tr?1250*tr.scale:4;
        const [p0x,p0y]=projectFactory(50,50,0);
        const [px1,py1]=projectFactory(50+rUnits,50,0);
        const [px2,py2]=projectFactory(50,50+rUnits,0);
        const rx=Math.max(24,Math.hypot(px1-p0x,px2-p0x)*0.95);
        const ry=Math.max(12,Math.hypot(py1-p0y,py2-p0y)*0.95);
        safetyRing.setAttribute('rx',rx.toFixed(1));
        safetyRing.setAttribute('ry',ry.toFixed(1));
        safetyRing.setAttribute('visibility','visible');
      }else{
        safetyRing.setAttribute('visibility','hidden');
      }
    }
    const nextKind=vehicleModelKind(vehicle.vehicle_id,graph);
    const kindChanged=nextKind!==marker.kind;
    if(kindChanged)marker.kind=nextKind;
    let worldYaw=marker.worldYaw??0;
    const edgeIds=vehicle.road_edge||[];
    const [from,to]=edgeIds.map(id=>isoPoints.get(id));
    if(vehicle.online&&from&&to){
      const edgeDeg=graph.edge_headings?.[edgeIds[0]+'->'+edgeIds[1]];
      if(Number.isFinite(edgeDeg)){
        worldYaw=headingDegToWorldYaw(edgeDeg);
      }else{
        const step=graph.units==='mm'?(Math.PI/4):(Math.PI/2);
        const count=graph.units==='mm'?8:4;
        const turns=Math.round(Math.atan2(to.sy-from.sy,to.sx-from.sx)/step);
        worldYaw=((turns+count)%count)*step;
      }
    }else if(vehicle.online&&graph.units==='mm'&&vehicle.current_node){
      const parked=isoPoints.get(vehicle.current_node);
      if(parked&&Number.isFinite(parked.heading_deg)){
        worldYaw=headingDegToWorldYaw(parked.heading_deg);
      }else if(parked&&parked.kind==='station'){
        const [ux,uy]=stationFrontVector(graph,parked);
        const turns=Math.round(Math.atan2(-uy,ux)/(Math.PI/4));
        worldYaw=((turns+8)%8)*(Math.PI/4);
      }
    }
    const nextYaw=((worldYaw+isoAngleRad())%(Math.PI*2)+Math.PI*2)%(Math.PI*2);
    marker.worldYaw=worldYaw;
    if(kindChanged||Math.abs(nextYaw-marker.yaw)>1e-4||modelScale!==marker.scale){
      updateIsoVehicleSprite(marker,marker.kind,nextYaw,modelScale);
      marker.yaw=nextYaw;
      marker.scale=modelScale;
      ring.setAttribute('rx',24*modelScale);
      ring.setAttribute('ry',11*modelScale);
      const lh=Math.max(26,(factoryModels.catalog[marker.kind]?.label||labelHeight)*modelScale);
      label.setAttribute('y',-lh);
      battery.setAttribute('y',-lh+12);
    }
    const [vx,vy]=scenePoint(graph,vehicle.x,vehicle.y);
    const selected=vehicle.vehicle_id===observed;
    const phase=vehicle.dispatch_code==='RECONNECT_REVIEW'?'重連待核對':status(vehicle);
    group.setAttribute('transform',`translate(${projectFactory(vx,vy).join(' ')})`);
    group.setAttribute('aria-pressed',String(selected));
    group.classList.toggle('selected',selected);
    group.classList.toggle('offline',!vehicle.online);
    group.classList.toggle('loaded',Boolean(vehicle.loaded));
    const charge=Number.isFinite(vehicle.battery)?vehicle.battery+'%':'—';
    battery.textContent=vehicle.online?(charge+(vehicle.loaded?' · 有貨':'')):phase;
    title.textContent=[vehicle.vehicle_id,phase,vehicle.active?.task_id,vehicle.dispatch_reason].filter(Boolean).join(' · ');
    group.setAttribute('aria-label',title.textContent);
    group.style.display='';
  }
  for(const [id,marker] of isoVehicles)if(!visible.has(id))marker.group.style.display='none';
  const selected=vehicles.find(car=>car.vehicle_id===observed);
  const detail=selected?.online?status(selected):selected?.dispatch_reason;
  isoNotice.textContent=[observed,detail||'等待有效車況',selected?.current_node,
    selected?.online&&selected.active?.task_id].filter(Boolean).join(' · ');
}

if(role!=='agv'){
  setFactoryView(savedFactoryView());
  window.addEventListener('pageshow',event=>{
    if(event.persisted)setFactoryView(savedFactoryView());
  });
}
