let libraryKind='agv';
const libraryLinks=new Map();
const libraryViewers=new Map();
const libraryAngle=$('library-angle');
const libraryZoom=$('library-zoom');
const libraryPose=$('library-pose');
const rollerControls=$('library-roller-controls');
let libraryFrame=0;

function refreshRollerStatus(viewer){
  const output=$('library-roller-status');
  if(output.value!==viewer.status)output.value=viewer.status;
}

function runRollerAnimation(viewer){
  if(libraryFrame||!viewer.isAnimating())return;
  let previous=performance.now();
  function frame(now){
    libraryFrame=0;
    if(libraryKind!=='roller'||$('view-models').hidden)return;
    viewer.update(Math.max(0,Math.min(.1,(now-previous)/1000)));
    previous=now;
    drawLibraryModel();
    refreshRollerStatus(viewer);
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
  runRollerAnimation(viewer);
});

function drawLibraryModel(){
  const angle=Number(libraryAngle.value);
  const zoom=Number(libraryZoom.value);
  $('library-angle-value').textContent=angle+'°';
  $('library-zoom-value').textContent=zoom+'%';
  const canvas=$('library-model-canvas');
  const view={angle,zoom:zoom/100,pose:libraryPose.value};
  const model=factoryModels.catalog[libraryKind];
  if(model.viewer){
    const viewer=libraryViewers.get(model.viewer)?.viewer;
    canvas.dataset.modelSource=viewer?'glb':'';
    if(viewer)viewer.drawPreview(canvas,view);
    else canvas.getContext('2d').clearRect(0,0,canvas.width,canvas.height);
    return;
  }
  factoryModels.drawPreview(canvas,libraryKind,view);
}

function loadLibraryViewer(url){
  let entry=libraryViewers.get(url);
  if(!entry){
    entry={loading:import(url).then(module=>module.createViewer()).then(viewer=>{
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
  const entries=Object.entries(factoryModels.catalog);
  if(!libraryLinks.size){
    for(const [kind,model] of entries){
      const link=document.createElement('a');
      link.href='#models/'+model.id;
      const code=document.createElement('code');
      code.textContent=model.id;
      const name=document.createElement('span');
      name.textContent=model.name;
      link.append(code,name);
      $('model-library-list').append(link);
      libraryLinks.set(kind,link);
    }
  }
  const id=hash?.split('/')[1]?.toUpperCase();
  const kind=entries.find(([,model])=>model.id===id)?.[0]||'agv';
  if(kind!==libraryKind)libraryPose.value='stowed';
  libraryKind=kind;
  const model=factoryModels.catalog[kind];
  for(const [key,link] of libraryLinks){
    if(key===kind)link.setAttribute('aria-current','true');
    else link.removeAttribute('aria-current');
  }
  $('library-model-id').textContent=model.id;
  $('library-model-name').textContent=model.name;
  $('library-model-canvas').setAttribute('aria-label',model.id+' '+model.name+' 等角模型');
  $('library-dimensions').textContent=model.dimensions;
  $('library-usage').textContent=model.usage||(model.stations||fleetConfig.map(vehicle=>vehicle.id)).join('、');
  $('library-model-detail').textContent=model.detail;
  $('library-pose-field').hidden=kind!=='agv';
  rollerControls.hidden=kind!=='roller';
  rollerControls.disabled=!libraryViewers.get(model.viewer)?.viewer;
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
      loadStatus.textContent=loaded?'':'無法載入 3D 模型。請確認瀏覽器支援 WebGL，再重新整理。';
      if(loaded&&kind==='roller'){
        const viewer=libraryViewers.get(model.viewer).viewer;
        rollerControls.disabled=false;
        refreshRollerStatus(viewer);
        runRollerAnimation(viewer);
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
  const id=factoryModels.catalog[libraryKind].id;
  const feedback=$('library-copy-status');
  try{
    await navigator.clipboard.writeText(id);
    if(factoryModels.catalog[libraryKind].id===id)feedback.textContent='已複製 '+id;
  }catch{
    if(factoryModels.catalog[libraryKind].id===id)feedback.textContent='請選取編號 '+id+' 手動複製';
  }
};
