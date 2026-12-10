let mapZoom=1,mapFitWidth=0,mapFitHeight=0;
let factoryView='2d';
let isoAngleDeg=0;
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
const isoRotLeft=document.createElement('button');
isoRotLeft.type='button';isoRotLeft.textContent='↺';isoRotLeft.title='向左旋轉 3D 視角 45°';isoRotLeft.setAttribute('aria-label','向左旋轉 3D 視角 45 度');
const isoAngleLabel=document.createElement('button');
isoAngleLabel.type='button';isoAngleLabel.id='iso-angle-label';isoAngleLabel.textContent='0°';isoAngleLabel.title='點擊回正 0° 視角';isoAngleLabel.setAttribute('aria-label','重設 3D 視角角度');
const isoRotRight=document.createElement('button');
isoRotRight.type='button';isoRotRight.textContent='↻';isoRotRight.title='向右旋轉 3D 視角 45°';isoRotRight.setAttribute('aria-label','向右旋轉 3D 視角 45 度');
function rotateFactoryIso(delta){
  isoAngleDeg=delta===null?0:(isoAngleDeg+delta+360)%360;
  isoAngleLabel.textContent=isoAngleDeg+'°';
  isoGraphKey='';
  if(snapshot)renderFactoryIso(snapshot);
}
isoRotLeft.onclick=()=>rotateFactoryIso(-45);
isoRotRight.onclick=()=>rotateFactoryIso(45);
isoAngleLabel.onclick=()=>rotateFactoryIso(null);
isoRotateBox.append(isoRotLeft,isoAngleLabel,isoRotRight);
if(role!=='agv')viewSwitch.after(isoRotateBox);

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
let sceneGraphRef=null,sceneTransform=null;
function getSceneTransform(graph){
  if(!graph||graph.units!=='mm')return null;
  if(sceneGraphRef===graph&&sceneTransform)return sceneTransform;
  const xs=graph.nodes.map(n=>n.x).filter(Number.isFinite);
  const ys=graph.nodes.map(n=>n.y).filter(Number.isFinite);
  for(const eq of graph.equipment||[]){
    if(Number.isFinite(eq.x)&&Number.isFinite(eq.w)){xs.push(eq.x,eq.x+eq.w);}
    if(Number.isFinite(eq.y)&&Number.isFinite(eq.h)){ys.push(eq.y,eq.y+eq.h);}
  }
  if(!xs.length||!ys.length)return null;
  const padMm=1800;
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
function stationEquipmentPlacement(graph,node){
  const [ux,uy]=stationFrontVector(graph,node);
  const side=node.equipment_side||(node.category==='charging'?'right':'front');
  const isCharger=node.model_id==='EQP-006'||node.model_id==='EQP-007'||(!node.model_id&&node.category==='charging');
  if(side==='center'){
    const horizontal=Math.abs(ux)>=Math.abs(uy);
    const w=isCharger?700:(horizontal?1600:2000);
    const h=isCharger?700:(horizontal?2000:1600);
    return {x:node.x,y:node.y,w,h,ux,uy,px:ux,py:uy,side:'center',matched:null};
  }
  if(side==='right'||side==='left'){
    const px=side==='right'?uy:-uy,py=side==='right'?-ux:ux;
    const offsetMm=isCharger?950:1400;
    const horizontal=Math.abs(px)>=Math.abs(py);
    const w=isCharger?(horizontal?550:650):(horizontal?1200:1800);
    const h=isCharger?(horizontal?650:550):(horizontal?1800:1200);
    return {x:node.x+px*offsetMm,y:node.y+py*offsetMm,w,h,ux,uy,px,py,side,matched:null};
  }
  if(side==='rear'){
    const px=-ux,py=-uy;
    const offsetMm=isCharger?1100:1550;
    const depthMm=isCharger?550:1560;
    const widthMm=isCharger?450:2280;
    const horizontal=Math.abs(px)>=Math.abs(py);
    return {
      x:node.x+px*offsetMm,
      y:node.y+py*offsetMm,
      w:horizontal?depthMm:widthMm,
      h:horizontal?widthMm:depthMm,
      ux,uy,px,py,side:'rear',matched:null
    };
  }
  const equipment=graph.equipment||[];
  const byCode=node.code?equipment.find(eq=>eq.code&&eq.code.toLowerCase()===node.code.toLowerCase()):null;
  if(byCode&&!node.equipment_side){
    return {x:byCode.x+byCode.w/2,y:byCode.y+byCode.h/2,w:byCode.w,h:byCode.h,ux,uy,px:ux,py:uy,side:'front',matched:byCode};
  }
  const offsetMm=isCharger?1100:1550;
  const depthMm=isCharger?550:1560;
  const widthMm=isCharger?450:2280;
  const horizontal=Math.abs(ux)>=Math.abs(uy);
  return {
    x:node.x+ux*offsetMm,
    y:node.y+uy*offsetMm,
    w:horizontal?depthMm:widthMm,
    h:horizontal?widthMm:depthMm,
    ux,uy,px:ux,py:uy,side:'front',matched:null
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
$('map-viewport').addEventListener('pointerdown',e=>{if(e.pointerType!=='mouse'||e.button!==0||e.target.closest('[data-iso-vehicle]'))return;const v=$('map-viewport');mapDrag={x:e.clientX,y:e.clientY,left:v.scrollLeft,top:v.scrollTop};v.setPointerCapture(e.pointerId);v.classList.add('dragging');e.preventDefault();});
$('map-viewport').addEventListener('pointermove',e=>{if(!mapDrag)return;const v=$('map-viewport');v.scrollLeft=mapDrag.left-(e.clientX-mapDrag.x);v.scrollTop=mapDrag.top-(e.clientY-mapDrag.y);});
function endMapDrag(){mapDrag=null;$('map-viewport').classList.remove('dragging');}
$('map-viewport').addEventListener('pointerup',endMapDrag);$('map-viewport').addEventListener('pointercancel',endMapDrag);
new ResizeObserver(()=>{if(mapZoom===1)sizeFactoryMap(true);}).observe($('map-viewport'));
requestAnimationFrame(()=>sizeFactoryMap(true));
function showFactoryMapVersion(graph){
  const badge=$('factory-active-map');
  if(!badge)return;
  const ebdSuffix=graph?.units==='mm'?'（EBD 地圖）':'';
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
  const map=$('factory-map');map.querySelectorAll('[data-node]').forEach(n=>n.remove());map.querySelectorAll('.junction-marker').forEach(n=>n.remove());map.querySelectorAll('.ebd-equipment-2d').forEach(n=>n.remove());
  const isEbd=graph.units==='mm';
  const t=getSceneTransform(graph);
  map.querySelectorAll('.factory-zone').forEach(z=>{z.hidden=isEbd;});
  const categories={machine:'生產機台',transfer:'取放料站',warehouse:'倉儲',charging:'充電停靠',standby:'待命區',idle:'空閒停車區',passing:'避讓點',yield:'避讓點',waypoint:'路徑起點'};
  const cssCategoryMap={transfer:'machine',yield:'passing',waypoint:'standby'};
  const stations=graph.nodes.filter(n=>n.kind==='station');
  if(isEbd&&t){
    for(const eq of graph.equipment||[]){
      const [left,top]=scenePoint(graph,eq.x,eq.y+eq.h);
      const box=document.createElement('div');
      box.className='ebd-equipment-2d';
      box.style.left=left+'%';box.style.top=top+'%';
      box.style.width=(eq.w*t.scale)+'%';box.style.height=(eq.h*t.scale)+'%';
      box.textContent=eq.code||eq.name||'';
      box.title=(eq.code||eq.name||'設備')+'（'+Math.round(eq.w)+'×'+Math.round(eq.h)+' mm）';
      map.append(box);
    }
  }
  stations.forEach(n=>{
    const [sx,sy]=scenePoint(graph,n.x,n.y);
    const displayName=n.label||n.code||names[n.id]||n.id;
    names[n.id]=n.code?(n.label?n.code+' · '+n.label:n.code):displayName;
    coordinates[n.id]=[sx,sy];
    const cssCat=cssCategoryMap[n.category]||n.category||'machine';
    if(isEbd&&t){
      const pad=document.createElement('div');
      pad.className='station factory-station ebd-tag-pad type-'+cssCat;
      pad.dataset.node=n.id;pad.dataset.category=n.category;
      pad.style.left=sx+'%';pad.style.top=sy+'%';
      pad.title='AGV 停靠點 · '+(n.code?n.code+' · ':'')+displayName+' · Tag '+n.id+' · '+(categories[n.category]||'站點');
      const code=document.createElement('b');code.textContent=n.code||'T'+n.id;
      const tag=document.createElement('small');tag.textContent='Tag '+n.id;
      pad.append(code,tag);
      map.append(pad);
      if(['transfer','machine','charging'].includes(n.category)){
        const placed=stationEquipmentPlacement(graph,n);
        if(!placed.matched){
          const [left,top]=scenePoint(graph,placed.x-placed.w/2,placed.y+placed.h/2);
          const eqBox=document.createElement('div');
          eqBox.className='ebd-equipment-2d type-'+cssCat;
          eqBox.style.left=left+'%';eqBox.style.top=top+'%';
          eqBox.style.width=(placed.w*t.scale)+'%';eqBox.style.height=(placed.h*t.scale)+'%';
          eqBox.textContent=n.category==='charging'?'充電站':(n.code||n.label||'設備');
          eqBox.title=(n.code||displayName)+(n.category==='charging'?' 充電站（位於 Tag '+n.id+' AGV 右側）':' 設備（位於 Tag '+n.id+' 正前方）');
          map.append(eqBox);
        }
      }
      return;
    }
    const card=document.createElement('div');card.className='station factory-station type-'+cssCat+(sx>90?' side-right':'');card.dataset.node=n.id;card.dataset.category=n.category;card.style.left=sx+'%';card.style.top=sy+'%';card.title=(n.code?n.code+' · ':'')+displayName+' · '+n.id+' · '+(categories[n.category]||'站點');
    const icon=document.createElement('span');icon.className='station-icon';icon.textContent=({charging:'ϟ',standby:'◎',waypoint:'◎',idle:'P',warehouse:'▤',passing:'↔',yield:'↔'}[n.category]||'▥');const label=document.createElement('b');label.textContent=n.code||displayName;const code=document.createElement('span');code.className='station-code';code.textContent=n.id;const status=document.createElement('small');status.textContent='空閒';card.append(icon,label,code,status);map.append(card);
  });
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
  $('factory-count').textContent=stations.length+' 個站點 · '+graph.nodes.filter(n=>n.kind==='junction').length+' 個路徑點 · '+graph.edges.length+' 條道路'+(isEbd?'（EBD mm 座標）':'');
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
  return [535+5*rx-4.1*ry,95+2.32*rx+2.18*ry-height];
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
function renderIsoEquipmentModel(modelId,cx,cy,sw,sd,modelScale,labelText,faceYaw,titleText,physH){
  const [px,py]=projectFactory(cx,cy);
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
    updateFactoryModel(image,spriteKind,px,py,faceYaw,modelScale*(spriteKind==='charging'?1.12:1));
    el.append(image);
    if(labelText)el.append(isoLabel(px,py-40*modelScale,labelText,'iso-junction-label'));
  }else if(modelId==='EQP-002'){
    el=isoOven(cx,cy,sw,sd,(physH||2.6)*30*modelScale,false,labelText);
  }else if(modelId==='EQP-003'){
    el=isoOven(cx,cy,sw,sd,(physH||3.3)*30*modelScale,true,labelText);
  }else if(modelId==='EQP-005'){
    el=isoElevator(cx,cy,sw,sd,(physH||3.4)*30*modelScale,labelText);
  }else{
    el=isoEqp004(cx,cy,sw,sd,(physH||2.45)*30*modelScale,labelText);
  }
  if(titleText)el.prepend(factoryShape('title',{},titleText));
  return {depth:py,el};
}
function stationHasNearbyEquipment(graph,node){
  const [ux,uy]=stationFrontVector(graph,node);
  const fx=node.x+ux*1200,fy=node.y+uy*1200;
  return (graph.equipment||[]).some(eq=>
    fx>=eq.x-1200&&fx<=eq.x+eq.w+1200&&fy>=eq.y-1200&&fy<=eq.y+eq.h+1200
  );
}
function buildFactoryIso(graph){
  isoPoints.clear();isoEdges.clear();isoStops.clear();
  isoBase.replaceChildren();isoRoads.replaceChildren();isoStations.replaceChildren();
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
    const drawQueue=[];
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
      isoStations.append(station);

      // Place charging station / custom-configured station equipment, or fallback front equipment if no .agvlayout box covers this Tag.
      const customLayoutMatch=node.model_id&&(!node.equipment_side||node.equipment_side==='front')&&stationHasNearbyEquipment(graph,node);
      const hasCustom=Boolean(node.model_id||node.equipment_side)&&!customLayoutMatch;
      if(node.category==='charging'||hasCustom||(['transfer','machine'].includes(node.category)&&!stationHasNearbyEquipment(graph,node))){
        const placed=stationEquipmentPlacement(graph,node);
        const [eqSx,eqSy]=scenePoint(graph,placed.x,placed.y);
        const modelId=node.model_id||((node.code||'').toUpperCase()==='PS1'||node.category==='charging'?'EQP-006':'EQP-004');
        const sideLabel=({front:'AGV 車頭',rear:'AGV 車尾',left:'AGV 左側',right:'AGV 右側',center:'TAG 正上方'})[placed.side]||'AGV 車頭';
        const faceTurns=placed.side==='center'
          ? Math.round(Math.atan2(-placed.uy,placed.ux)/(Math.PI/2))
          : Math.round(Math.atan2(placed.py,-placed.px)/(Math.PI/2));
        const faceYaw=((faceTurns+4)%4)*(Math.PI/2)+isoAngleRad();
        const label=node.category==='charging'?'充電站':(node.code||modelId);
        const title=(node.code||node.label||'設備')+'（'+modelId+' · 位於 Tag '+node.id+' '+sideLabel+'）';
        drawQueue.push(renderIsoEquipmentModel(modelId,eqSx,eqSy,placed.w*t.scale,placed.h*t.scale,modelScale,label,faceYaw,title));
      }
    }
    // Render ALL .agvlayout equipment at their exact mm coordinates & sizes (honoring any station Tag's custom model_id!).
    const stationOverrides=projectedNodes.filter(n=>n.kind==='station'&&n.model_id&&(!n.equipment_side||n.equipment_side==='front'));
    for(const eq of graph.equipment||[]){
      const [cx,cy]=scenePoint(graph,eq.x+eq.w/2,eq.y+eq.h/2);
      const sw=eq.w*t.scale,sd=eq.h*t.scale;
      const code=(eq.code||eq.name||'').trim();
      const matchedStation=stationOverrides.find(n=>{
        if(n.code&&code&&n.code.toLowerCase()===code.toLowerCase())return true;
        const [ux,uy]=stationFrontVector(graph,n);
        const fx=n.x+ux*1200,fy=n.y+uy*1200;
        return fx>=eq.x-1200&&fx<=eq.x+eq.w+1200&&fy>=eq.y-1200&&fy<=eq.y+eq.h+1200;
      });
      const modelId=matchedStation?.model_id||(code.toUpperCase()==='PS1'?'EQP-006':'EQP-004');
      const physH=modelId==='EQP-003'?3.2:modelId==='EQP-005'?3.4:Math.min(eq.w,eq.h)<1000?1.45:2.45;
      const title=(code||'設備')+'（'+modelId+' · '+Math.round(eq.w)+'×'+Math.round(eq.h)+' mm）';
      drawQueue.push(renderIsoEquipmentModel(modelId,cx,cy,sw,sd,modelScale,code,isoAngleRad(),title,physH));
    }
    for(const item of drawQueue.sort((a,b)=>a.depth-b.depth))isoStations.append(item.el);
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
}

function vehicleModelKind(vehicleId){
  return vehicleId==='CT-SIM-02'?'roller':'agv';
}
function factoryIsoCar(vehicle){
  const id=vehicle.vehicle_id;
  let marker=isoVehicles.get(id);
  if(marker)return marker;
  const kind=vehicleModelKind(id);
  const color=fleetConfig.find(car=>car.id===id)?.color||'#326750';
  const group=factoryShape('g',{tabindex:0,role:'button','data-iso-vehicle':id,class:'iso-vehicle',style:'--iso-car-color:'+color});
  const title=factoryShape('title');
  const body=factoryShape('image',{'data-equipment-model':kind});
  updateFactoryModel(body,kind,0,0);
  const height=factoryModels.catalog[kind]?.label||66;
  const label=isoLabel(0,-height,id.replace('CT-SIM-','CT-'),'iso-car-label');
  const battery=isoLabel(0,-height+13,'','iso-car-battery');
  const ring=factoryShape('ellipse',{cx:0,cy:0,rx:24,ry:11,class:'iso-car-ring'});
  group.append(title,factoryShape('rect',{x:-22,y:-68,width:44,height:76,fill:'transparent'}),
    ring,body,label,battery);
  group.addEventListener('click',()=>observe(id));
  group.addEventListener('keydown',event=>{
    if(event.key==='Enter'||event.key===' '){event.preventDefault();observe(id);}
  });
  marker={group,title,battery,label,ring,body,kind,yaw:0,scale:1};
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
    const marker=factoryIsoCar(vehicle);
    const {group,title,battery,label,ring,body}=marker;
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
    if(Math.abs(nextYaw-marker.yaw)>1e-4||modelScale!==marker.scale){
      updateFactoryModel(body,marker.kind,0,0,nextYaw,modelScale);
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
