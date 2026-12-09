let mapZoom=1,mapFitWidth=0,mapFitHeight=0;
let factoryView='2d';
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

function activeFactoryMap(){return $(factoryView==='3d'?'factory-iso':'factory-map');}
function setFactoryView(view){
  if(!view||view===factoryView)return;
  factoryView=view;
  $('factory-map').hidden=view==='3d';
  $('factory-iso').hidden=view==='2d';
  isoNotice.hidden=view==='2d';
  isoModels.hidden=view==='2d';
  for(const [key,button] of viewButtons)button.setAttribute('aria-pressed',String(key===view));
  $('map-focus').value='all';
  sizeFactoryMap(true);
  if(view==='3d'){
    showFactoryModels();
    renderFactoryIso(snapshot);
    factoryModels.loadAgv().then(loaded=>{
      if(!loaded)return;
      for(const marker of isoVehicles.values())updateFactoryModel(marker.body,'agv',0,0,marker.yaw);
      const thumbnail=isoModels.querySelector('[data-equipment-model="agv"]');
      if(thumbnail)thumbnail.src=factoryModels.sprite('agv',0,true).href;
    });
  }
}

function sizeFactoryMap(reset=false){
  const viewport=$('map-viewport');if(!viewport||!viewport.clientWidth)return;
  if(reset){mapZoom=1;mapFitWidth=viewport.clientWidth;mapFitHeight=viewport.clientHeight;}
  const map=activeFactoryMap();map.style.setProperty('--canvas-width',Math.round(mapFitWidth*mapZoom)+'px');map.style.setProperty('--canvas-height',Math.round(mapFitHeight*mapZoom)+'px');
  $('map-zoom-label').textContent=Math.round(mapZoom*100)+'%';
  if(reset){viewport.scrollLeft=0;viewport.scrollTop=0;}
}
function zoomFactory(factor){const v=$('map-viewport'),map=activeFactoryMap(),oldWidth=map.offsetWidth,oldHeight=map.offsetHeight;if(!oldWidth||!oldHeight)return;const cx=(v.scrollLeft+v.clientWidth/2)/oldWidth,cy=(v.scrollTop+v.clientHeight/2)/oldHeight;mapZoom=Math.max(.75,Math.min(3,mapZoom*factor));sizeFactoryMap();v.scrollLeft=cx*map.offsetWidth-v.clientWidth/2;v.scrollTop=cy*map.offsetHeight-v.clientHeight/2;}
function expandFactory(open){document.body.classList.toggle('map-expanded',open);$('map-expand').textContent=open?'退出大圖':'大圖檢視';$('map-expand').setAttribute('aria-expanded',String(open));requestAnimationFrame(()=>sizeFactoryMap(true));}
$('map-expand').onclick=()=>expandFactory(!document.body.classList.contains('map-expanded'));
$('map-order').hidden=role==='agv';$('map-order').onclick=()=>{expandFactory(false);if(window.matchMedia('(max-width:760px)').matches)setComposer(true);else{$('from').focus();$('order-panel').scrollIntoView({block:'nearest'});}};
$('map-zoom-in').onclick=()=>zoomFactory(1.25);$('map-zoom-out').onclick=()=>zoomFactory(.8);$('map-fit').onclick=()=>{$('map-focus').value='all';sizeFactoryMap(true);};
$('map-focus').onchange=()=>{
  const regions={machine:[48,18],charging:[93,51],standby:[25,92],idle:[70,92]};
  const point=regions[$('map-focus').value];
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
$('map-viewport').addEventListener('pointerdown',e=>{if(e.pointerType!=='mouse'||e.button!==0||e.target.closest('[data-iso-vehicle]'))return;const v=$('map-viewport');mapDrag={x:e.clientX,y:e.clientY,left:v.scrollLeft,top:v.scrollTop};v.setPointerCapture(e.pointerId);v.classList.add('dragging');e.preventDefault();});
$('map-viewport').addEventListener('pointermove',e=>{if(!mapDrag)return;const v=$('map-viewport');v.scrollLeft=mapDrag.left-(e.clientX-mapDrag.x);v.scrollTop=mapDrag.top-(e.clientY-mapDrag.y);});
function endMapDrag(){mapDrag=null;$('map-viewport').classList.remove('dragging');}
$('map-viewport').addEventListener('pointerup',endMapDrag);$('map-viewport').addEventListener('pointercancel',endMapDrag);
new ResizeObserver(()=>{if(mapZoom===1)sizeFactoryMap(true);}).observe($('map-viewport'));
requestAnimationFrame(()=>sizeFactoryMap(true));
function buildFactoryStations(graph){
  const map=$('factory-map');map.querySelectorAll('[data-node]').forEach(n=>n.remove());map.querySelectorAll('.junction-marker').forEach(n=>n.remove());
  const categories={machine:'生產機台',warehouse:'倉儲',charging:'充電停靠',standby:'待命區',idle:'空閒停車區',passing:'避讓點'};
  graph.nodes.filter(n=>n.kind==='station').forEach(n=>{
    names[n.id]=n.label||names[n.id]||n.id;coordinates[n.id]=[n.x,n.y];
    const card=document.createElement('div');card.className='station factory-station type-'+n.category+(n.x>90?' side-right':'');card.dataset.node=n.id;card.dataset.category=n.category;card.style.left=n.x+'%';card.style.top=n.y+'%';card.title=(n.label||n.id)+' · '+n.id+' · '+(categories[n.category]||'站點');
    const icon=document.createElement('span');icon.className='station-icon';icon.textContent=({charging:'ϟ',standby:'◎',idle:'P',warehouse:'▤',passing:'↔'}[n.category]||'▥');const label=document.createElement('b');label.textContent=n.label||n.id;const code=document.createElement('span');code.className='station-code';code.textContent=n.id;const status=document.createElement('small');status.textContent='空閒';card.append(icon,label,code,status);map.append(card);
  });
  for(const id of ['from','to']){const select=$(id),selected=select.value;select.replaceChildren();for(const category of ['machine','warehouse','charging','standby','idle','passing']){const group=document.createElement('optgroup');group.label=categories[category];graph.nodes.filter(n=>n.kind==='station'&&n.category===category).forEach(n=>{const option=document.createElement('option');option.value=n.id;option.textContent=n.label+' · '+n.id;group.append(option);});select.append(group);}select.value=graph.nodes.some(n=>n.id===selected)?selected:(id==='from'?'A':'B');}
  updateTaskKind();
  $('factory-count').textContent=graph.nodes.filter(n=>n.kind==='station').length+' 個站點 · '+graph.nodes.filter(n=>n.kind==='junction').length+' 個路徑點 · '+graph.edges.length+' 條道路';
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

function showFactoryModels(){
  if(isoModels.childElementCount)return;
  const summary=document.createElement('summary');
  summary.textContent='查看設備模型與尺寸';
  const grid=document.createElement('div');
  grid.className='factory-model-grid';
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
  const note=document.createElement('p');
  note.textContent='機台與機電設備寬深依照片估算。廠區點位沿用 RCS 示意座標。';
  const library=document.createElement('a');
  library.href='#models';
  library.textContent='開啟 3D 設備模型庫';
  library.className='factory-model-library';
  isoModels.append(summary,grid,note,library);
}

function updateFactoryModel(image,kind,x,y,yaw=0){
  const sprite=factoryModels.sprite(kind,yaw);
  image.setAttribute('x',x-sprite.anchorX);
  image.setAttribute('y',y-sprite.anchorY);
  image.setAttribute('width',sprite.width);
  image.setAttribute('height',sprite.height);
  image.setAttribute('href',sprite.href);
  image.dataset.modelSource=sprite.source||'simulab';
}

function projectFactory(x,y,height=0){return [535+5*x-4.1*y,95+2.32*x+2.18*y-height];}
function isoPolygon(points,attributes){
  return factoryShape('polygon',{points:points.map(point=>projectFactory(...point).join(',')).join(' '),...attributes});
}
function isoRect(x,y,width,depth,height){
  return [[x,y,height],[x+width,y,height],[x+width,y+depth,height],[x,y+depth,height]];
}
function isoBlock(x,y,width,depth,height,color){
  const [a,b,c,d]=isoRect(x-width/2,y-depth/2,width,depth,height);
  const floor=([px,py])=>[px,py,0];
  return [
    isoPolygon([b,c,floor(c),floor(b)],{fill:color,filter:'brightness(.72)'}),
    isoPolygon([c,d,floor(d),floor(c)],{fill:color,filter:'brightness(.86)'}),
    isoPolygon([a,b,c,d],{fill:color}),
  ];
}
function isoLabel(x,y,text,className,attributes={}){
  return factoryShape('text',{x,y,class:className,'text-anchor':'middle',...attributes},text);
}
const isoPoints=new Map(),isoEdges=new Map(),isoStops=new Map(),isoVehicles=new Map();
let isoGraphKey='',isoLatest=null;

function buildFactoryIso(graph){
  isoPoints.clear();isoEdges.clear();isoStops.clear();
  isoBase.replaceChildren();isoRoads.replaceChildren();isoStations.replaceChildren();
  const floor=isoRect(0,0,100,100,0);
  const [,b,c,d]=floor;
  isoBase.append(
    isoPolygon([b,c,[100,100,-11],[100,0,-11]],{fill:'#bac9bd'}),
    isoPolygon([c,d,[0,100,-11],[100,100,-11]],{fill:'#cdd8cb'}),
    isoPolygon(floor,{fill:'#f6f8f1',stroke:'#b6c8ba','stroke-width':2}),
  );
  for(const [x,y,width,depth,label,fill] of [
    [5,1,79,17,'生產／加工區','#e1e9f1'],
    [86,20,13,61,'充電區','#eee2f5'],
    [5,87,38,12,'待命區','#deecdc'],
    [46,87,39,12,'空閒停車區','#e1eef5'],
  ]){
    isoBase.append(isoPolygon(isoRect(x,y,width,depth,0),{fill,stroke:'#aabbb1','stroke-dasharray':'5 4'}));
    isoBase.append(isoLabel(...projectFactory(x+width/2,y+depth*.8),label,'iso-zone-label'));
  }
  graph.nodes.forEach(node=>isoPoints.set(node.id,node));
  for(const edge of graph.edges){
    const from=isoPoints.get(edge.from),to=isoPoints.get(edge.to);
    if(!from||!to)continue;
    const [x1,y1]=projectFactory(from.x,from.y),[x2,y2]=projectFactory(to.x,to.y);
    const road=factoryShape('path',{d:`M${x1} ${y1}L${x2} ${y2}`,class:'iso-road'});
    isoRoads.append(road);
    isoEdges.set(edge.id,road);
    if(!edge.bidirectional){
      const x=(x1+x2)/2,y=(y1+y2)/2,angle=Math.atan2(y2-y1,x2-x1)*180/Math.PI;
      isoRoads.append(factoryShape('path',{d:'M-4 -4 L5 0 L-4 4 Z',fill:'#526e60',transform:`translate(${x} ${y}) rotate(${angle})`}));
    }
  }
  const styles={warehouse:['#9a9e86',12],standby:['#8caf8d',5],idle:['#81a9bc',5],passing:['#a6b6a8',3]};
  const depth=node=>projectFactory(node.x,node.y)[1];
  for(const node of [...graph.nodes].sort((a,b)=>depth(a)-depth(b))){
    const [x,y]=projectFactory(node.x,node.y);
    if(node.kind==='junction'){
      isoStations.append(factoryShape('circle',{cx:x,cy:y,r:3,fill:'#fdfef9',stroke:'#607a6e'}),isoLabel(x,y+13,node.id,'iso-junction-label'));
      continue;
    }
    const station=factoryShape('g',{class:'iso-station','data-iso-station':node.id});
    const title=factoryShape('title',{},node.label||node.id);
    station.append(title,factoryShape('ellipse',{cx:x,cy:y,rx:23,ry:10,class:'iso-station-outline'}));
    const kind=Object.keys(factoryModels.catalog).find(key=>factoryModels.catalog[key].stations?.includes(node.id));
    if(kind){
      const image=factoryShape('image',{'data-equipment-model':kind});
      updateFactoryModel(image,kind,x-8,y-12);
      station.append(image,isoLabel(x,y+10,node.id,'iso-station-label'));
    }else{
      const [color,height]=styles[node.category]||styles.passing;
      station.append(...isoBlock(node.x,node.y,4.5,4.2,height,color),isoLabel(x,y-height-8,node.id,'iso-station-label'));
    }
    isoStops.set(node.id,{station,title});
    isoStations.append(station);
  }
}

function factoryIsoCar(vehicle){
  const id=vehicle.vehicle_id;
  let marker=isoVehicles.get(id);
  if(marker)return marker;
  const color=fleetConfig.find(car=>car.id===id)?.color||'#326750';
  const group=factoryShape('g',{tabindex:0,role:'button','data-iso-vehicle':id,class:'iso-vehicle',style:'--iso-car-color:'+color});
  const title=factoryShape('title');
  const body=factoryShape('image',{'data-equipment-model':'agv'});
  updateFactoryModel(body,'agv',0,0);
  const height=factoryModels.catalog.agv.label;
  const label=isoLabel(0,-height,id.replace('CT-SIM-','CT-'),'iso-car-label');
  const battery=isoLabel(0,-height+13,'','iso-car-battery');
  group.append(title,factoryShape('rect',{x:-22,y:-68,width:44,height:76,fill:'transparent'}),
    factoryShape('ellipse',{cx:0,cy:0,rx:24,ry:11,class:'iso-car-ring'}),body,label,battery);
  group.addEventListener('click',()=>observe(id));
  group.addEventListener('keydown',event=>{
    if(event.key==='Enter'||event.key===' '){event.preventDefault();observe(id);}
  });
  marker={group,title,battery,body,yaw:0};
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
    isoRoutes.append(factoryShape('polyline',{points:points.map(node=>projectFactory(node.x,node.y).join(',')).join(' '),
      stroke:color,class:'iso-active-route'}));
  }
  const visible=new Set();
  for(const vehicle of vehicles){
    if(!Number.isFinite(vehicle.x)||!Number.isFinite(vehicle.y))continue;
    visible.add(vehicle.vehicle_id);
    const marker=factoryIsoCar(vehicle);
    const {group,title,battery,body}=marker;
    const [from,to]=(vehicle.road_edge||[]).map(id=>isoPoints.get(id));
    if(vehicle.online&&from&&to){
      const turns=Math.round(Math.atan2(to.y-from.y,to.x-from.x)/(Math.PI/2));
      const yaw=((turns+4)%4)*(Math.PI/2);
      if(yaw!==marker.yaw){
        updateFactoryModel(body,'agv',0,0,yaw);
        marker.yaw=yaw;
      }
    }
    const selected=vehicle.vehicle_id===observed;
    const phase=vehicle.dispatch_code==='RECONNECT_REVIEW'?'重連待核對':status(vehicle);
    group.setAttribute('transform',`translate(${projectFactory(vehicle.x,vehicle.y).join(' ')})`);
    group.setAttribute('aria-pressed',String(selected));
    group.classList.toggle('selected',selected);
    group.classList.toggle('offline',!vehicle.online);
    const charge=Number.isFinite(vehicle.battery)?vehicle.battery+'%':'—';
    battery.textContent=vehicle.online?charge:phase;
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
