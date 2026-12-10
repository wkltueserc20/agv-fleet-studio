// 共用模型主庫 R4：相同型號共用名稱，原 EQ 編號屬於各專案。
const Shared3DCatalog = Object.freeze([
  {
    "key": "forklift-old",
    "id": "AGV-001",
    "category": "AGV 車輛",
    "name": "牙叉式 AGV（舊款）",
    "fleet": "EQ-001",
    "uph": "EQ-001"
  },
  {
    "key": "latent",
    "id": "AGV-002",
    "category": "AGV 車輛",
    "name": "潛伏式 AGV",
    "fleet": "EQ-011",
    "uph": "EQ-002"
  },
  {
    "key": "roller",
    "id": "AGV-003",
    "category": "AGV 車輛",
    "name": "滾筒式 AGV",
    "fleet": "EQ-002",
    "uph": "EQ-008"
  },
  {
    "key": "forklift-115ct1125",
    "id": "AGV-004",
    "category": "AGV 車輛",
    "name": "牙叉式 AGV 115CT1125",
    "fleet": "EQ-003",
    "uph": "EQ-009"
  },
  {
    "key": "compact-lifting-hd",
    "id": "AGV-005",
    "category": "AGV 車輛",
    "name": "緊湊型升降 AGV（HD）",
    "fleet": "AGV-005",
    "uph": "AGV-005"
  },
  {
    "key": "enclosure",
    "id": "EQP-001",
    "category": "製程設備",
    "name": "護罩式機台",
    "fleet": "EQ-005",
    "uph": "EQ-011"
  },
  {
    "key": "cabinet-oven",
    "id": "EQP-002",
    "category": "製程設備",
    "name": "櫃式烤箱",
    "fleet": "EQ-012",
    "uph": "EQ-003"
  },
  {
    "key": "port-oven",
    "id": "EQP-003",
    "category": "製程設備",
    "name": "上下層 PORT 烤箱",
    "fleet": "EQ-013",
    "uph": "EQ-004"
  },
  {
    "key": "transfer",
    "id": "EQP-004",
    "category": "搬運與對接",
    "name": "護罩式轉框機",
    "fleet": "EQ-014",
    "uph": "EQ-005"
  },
  {
    "key": "elevator",
    "id": "EQP-005",
    "category": "搬運與對接",
    "name": "電梯對接設備",
    "fleet": "EQ-015",
    "uph": "EQ-007"
  },
  {
    "key": "ct0804-collision",
    "id": "EQP-009",
    "category": "搬運與對接",
    "name": "CT0804 雙層輸送設備（碰撞模型）",
    "fleet": "EQP-009",
    "uph": "EQP-009"
  },
  {
    "key": "charger-fleet",
    "id": "EQP-006",
    "category": "支援設備",
    "name": "充電站（AGV 開發版）",
    "fleet": "EQ-006",
    "uph": "EQ-012"
  },
  {
    "key": "charger-uph",
    "id": "EQP-007",
    "category": "支援設備",
    "name": "充電站（欣興 UPH 版）",
    "fleet": "EQ-017",
    "uph": "EQ-006"
  },
  {
    "key": "electrical",
    "id": "EQP-008",
    "category": "支援設備",
    "name": "機電設備",
    "fleet": "EQ-008",
    "uph": "EQ-013"
  },
  {
    "key": "frame-36",
    "id": "LOAD-001",
    "category": "載具",
    "name": "36 槽深灰鋁框",
    "fleet": "EQ-010",
    "uph": "EQ-010"
  }
].map(Object.freeze));

const catalogNaming = new Map(Shared3DCatalog.map(row=>[row.fleet,row]));
const catalogName = model => catalogNaming.get(model.id)?.name ?? model.name;
const catalogId = model => catalogNaming.get(model.id)?.id ?? model.id;
const sharedLibraryExtras = Object.freeze({
  'ct0804-collision': ['長 665 × 寬 750 × 高 2,527 mm','CT0804 碰撞版 GLB。原檔不含動作，僅供模型庫預覽。'],
  'compact-lifting-hd': ['長 981 × 寬 856 × 高 521 mm（收合外廓）','可播放原始 GLB 的 8 個動作，僅供模型庫預覽。'],
  latent: ['長 1,200 × 寬 800 × 高 400 mm','低車身頂升平台，沿用欣興 UPH 的模型。'],
  'cabinet-oven': ['預覽寬 2,200 × 深 1,300 × 高 2,600 mm','原版櫃式烤箱，支援一個或左右並排的 PORT。'],
  'port-oven': ['預覽寬 1,800 × 深 1,400 × 高 3,500 mm','同一面設上下兩層 PORT，各容納一框。'],
  transfer: ['預覽寬 2,000 × 深 1,500 × 高 2,500 mm','原版有護罩轉框機，不是 AGV 開發的護罩式機台。'],
  elevator: ['預覽井道高 3,600 mm、托座高 520 mm','剖視預覽。T 框以托座支撐，潛伏式 AGV 從開口駛入。'],
  'charger-uph': ['本體寬 550 × 深 400 mm，含燈高 1,476 mm','沿用欣興 UPH 的斜面控制台與充電燈號造型。'],
});
const libraryCatalog = Object.freeze(Object.fromEntries(Shared3DCatalog.map(row=>{
  const native=Object.entries(factoryModels.catalog).find(([,model])=>model.id===row.fleet);
  if(native)return native;
  const [dimensions,detail]=sharedLibraryExtras[row.key];
  return [row.key,{id:row.fleet,name:row.name,dimensions,detail,
    usage:'僅模型庫預覽 · 尚未配置到這個專案',
    viewer:'/assets/shared-library/uph-r3.mjs'+(row.key==='ct0804-collision'?'?v=ct0804-r5':row.key==='compact-lifting-hd'?'?v=agv005-motion':'')+'#'+row.key,shared:true}];
})));
let libraryKind='agv';
const libraryLinks=new Map();
const libraryViewers=new Map();
const libraryAngle=$('library-angle');
const libraryZoom=$('library-zoom');
const libraryPose=$('library-pose');
const rollerControls=$('library-roller-controls');
const animationControls=$('library-animation');
const animationSelect=$('library-clip');
const animationPlay=$('library-play-clip');
const animationReset=$('library-reset-clip');
const animationStatus=$('library-clip-status');
const animationLabels={
  Drive_Forward:'前進',Drive_Backward:'後退',Strafe_Left:'左移',Strafe_Right:'右移',
  Rotate_CCW:'逆時針旋轉',Lift_Up:'升降台上升',Lift_Down:'升降台下降',Lift_Cycle:'升降循環',
  Fork_Extend:'伸出貨叉',Fork_Retract:'收回貨叉',Pick_Motion:'取料',Place_Motion:'放料',
};
let libraryFrame=0;

function refreshRollerStatus(viewer){
  const output=$('library-roller-status');
  if(output.value!==viewer.status)output.value=viewer.status;
}

function runLibraryAnimation(viewer,onFrame){
  if(libraryFrame||!viewer.isAnimating())return;
  const kind=libraryKind;
  let previous=performance.now();
  function frame(now){
    libraryFrame=0;
    if(libraryKind!==kind||$('view-models').hidden)return;
    viewer.update(Math.max(0,Math.min(.1,(now-previous)/1000)));
    previous=now;
    drawLibraryModel();
    onFrame(viewer);
    if(viewer.isAnimating())libraryFrame=requestAnimationFrame(frame);
  }
  libraryFrame=requestAnimationFrame(frame);
}

rollerControls.addEventListener('click',event=>{
  const action=event.target.closest('button[data-roller]')?.dataset.roller;
  const viewer=libraryViewers.get(factoryModels.catalog.roller.viewer)?.viewer;
  if(!action||!viewer)return;
  viewer.command(action);
  refreshRollerStatus(viewer);
  drawLibraryModel();
  runLibraryAnimation(viewer,refreshRollerStatus);
});

function refreshClipStatus(viewer){
  const status=viewer.isAnimating()?'播放中':viewer.hasPlayed?'播放完成':'待命';
  if(animationStatus.value!==status)animationStatus.value=status;
}

animationPlay.onclick=()=>{
  const viewer=libraryViewers.get(libraryCatalog[libraryKind].viewer)?.viewer;
  if(!viewer?.clips?.length)return;
  viewer.play(animationSelect.value);
  drawLibraryModel();
  refreshClipStatus(viewer);
  runLibraryAnimation(viewer,refreshClipStatus);
};
animationReset.onclick=()=>{
  const viewer=libraryViewers.get(libraryCatalog[libraryKind].viewer)?.viewer;
  if(!viewer?.clips?.length)return;
  cancelAnimationFrame(libraryFrame);
  libraryFrame=0;
  viewer.reset();
  drawLibraryModel();
  refreshClipStatus(viewer);
};

function drawLibraryModel(){
  const angle=Number(libraryAngle.value);
  const zoom=Number(libraryZoom.value);
  $('library-angle-value').textContent=angle+'°';
  $('library-zoom-value').textContent=zoom+'%';
  const canvas=$('library-model-canvas');
  const view={angle,zoom:zoom/100,pose:libraryPose.value};
  const model=libraryCatalog[libraryKind];
  if(model.viewer){
    const viewer=libraryViewers.get(model.viewer)?.viewer;
    canvas.dataset.modelSource=viewer?(model.shared?'shared-library':'glb'):'';
    if(viewer)viewer.drawPreview(canvas,view);
    else canvas.getContext('2d').clearRect(0,0,canvas.width,canvas.height);
    return;
  }
  factoryModels.drawPreview(canvas,libraryKind,view);
}

function loadLibraryViewer(url){
  let entry=libraryViewers.get(url);
  if(!entry){
    entry={loading:import(url.split('#')[0]).then(module=>module.createViewer(url.split('#')[1])).then(viewer=>{
      entry.viewer=viewer;
      return true;
    }).catch(error=>{
      console.warn('設備模型無法載入',error);
      libraryViewers.delete(url);
      return false;
    })};
    libraryViewers.set(url,entry);
  }
  return entry.loading;
}

function showModelLibrary(hash){
  const entries=Object.entries(libraryCatalog);
  if(!libraryLinks.size){

    let category='';
    const ids=[...catalogNaming.keys()];
    const rank=id=>ids.includes(id)?ids.indexOf(id):ids.length;
    for(const [kind,model] of [...entries].sort((a,b)=>rank(a[1].id)-rank(b[1].id))){
      const group=catalogNaming.get(model.id)?.category ?? '其他設備';
      if(group!==category){
        category=group;
        const heading=document.createElement('h3');
        heading.className='model-category';
        heading.textContent=category;
        $('model-library-list').append(heading);
      }
      const link=document.createElement('a');
      link.href='#models/'+catalogId(model);
      const code=document.createElement('code');
      code.textContent=catalogId(model);
      const name=document.createElement('span');
      name.textContent=catalogName(model);
      link.append(code,name);
      $('model-library-list').append(link);
      libraryLinks.set(kind,link);
    }
  }
  const id=hash?.split('/')[1]?.toUpperCase();
  const kind=entries.find(([,model])=>catalogId(model)===id||model.id===id)?.[0]||'agv';
  if(kind!==libraryKind){
    if(libraryKind==='compact-lifting-hd')libraryViewers.get(libraryCatalog[libraryKind].viewer)?.viewer?.reset();
    libraryPose.value='stowed';
    cancelAnimationFrame(libraryFrame);
    libraryFrame=0;
  }
  libraryKind=kind;
  const model=libraryCatalog[kind];
  for(const [key,link] of libraryLinks){
    if(key===kind)link.setAttribute('aria-current','true');
    else link.removeAttribute('aria-current');
  }
  $('library-model-id').textContent=catalogId(model);
  $('library-model-name').textContent=catalogName(model);
  $('library-model-canvas').setAttribute('aria-label',catalogId(model)+' '+catalogName(model)+' 等角模型');
  $('library-dimensions').textContent=model.dimensions;
  $('library-usage').textContent=model.usage||(model.stations||fleetConfig.map(vehicle=>vehicle.id)).join('、');
  $('library-model-detail').textContent=model.detail;
  const simulation=$('library-simulation');
  simulation.hidden=!model.simulation;
  if(model.simulation)simulation.href=model.simulation;
  else simulation.removeAttribute('href');
  $('library-pose-field').hidden=kind!=='agv';
  rollerControls.hidden=kind!=='roller';
  rollerControls.disabled=!libraryViewers.get(model.viewer)?.viewer;
  animationControls.hidden=kind!=='ovenAgv'&&kind!=='compact-lifting-hd';
  animationSelect.disabled=animationPlay.disabled=animationReset.disabled=true;
  $('library-copy-status').textContent='';
  const loadStatus=$('library-model-load');
  loadStatus.hidden=true;
  drawLibraryModel();
  if(model.viewer){
    loadStatus.hidden=Boolean(libraryViewers.get(model.viewer)?.viewer);
    loadStatus.textContent='正在載入 3D 模型…';
    loadLibraryViewer(model.viewer).then(loaded=>{
      if(libraryKind!==kind)return;
      drawLibraryModel();
      loadStatus.hidden=loaded;
      loadStatus.textContent=loaded?'':(model.shared?'共用 3D 預覽載入失敗，請重新整理。':'無法載入 3D 模型。請確認瀏覽器支援 WebGL，再重新整理。');
      if(loaded&&kind==='roller'){
        const viewer=libraryViewers.get(model.viewer).viewer;
        rollerControls.disabled=false;
        refreshRollerStatus(viewer);
        runLibraryAnimation(viewer,refreshRollerStatus);
      }
      if(loaded&&(kind==='ovenAgv'||kind==='compact-lifting-hd')){
        const viewer=libraryViewers.get(model.viewer).viewer;
        const selected=animationSelect.value;
        animationSelect.replaceChildren(...viewer.clips.map(clip=>new Option(animationLabels[clip]||clip,clip)));
        if(viewer.clips.includes(selected))animationSelect.value=selected;
        animationSelect.disabled=animationPlay.disabled=animationReset.disabled=!viewer.clips.length;
        refreshClipStatus(viewer);
        runLibraryAnimation(viewer,refreshClipStatus);
      }
    });
  }else if(kind==='agv'){
    factoryModels.loadAgv().then(loaded=>{
      if(libraryKind!=='agv')return;
      drawLibraryModel();
      loadStatus.hidden=loaded;
      loadStatus.textContent=loaded?'':'瀏覽器無法載入 GLB，現正顯示簡化預覽。';
    });
  }
}

libraryAngle.addEventListener('input',drawLibraryModel);
libraryZoom.addEventListener('input',drawLibraryModel);
libraryPose.addEventListener('change',drawLibraryModel);
$('library-reset-view').onclick=()=>{
  libraryAngle.value='0';
  libraryZoom.value='100';
  drawLibraryModel();
};
$('library-model-copy').onclick=async()=>{
  const id=catalogId(libraryCatalog[libraryKind]);
  const feedback=$('library-copy-status');
  try{
    await navigator.clipboard.writeText(id);
    if(catalogId(libraryCatalog[libraryKind])===id)feedback.textContent='已複製 '+id;
  }catch{
    if(catalogId(libraryCatalog[libraryKind])===id)feedback.textContent='請選取編號 '+id+' 手動複製';
  }
};
