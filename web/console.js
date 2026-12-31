var trackedTask=null,consoleTasksKey='';
function setComposer(open){document.body.classList.toggle('composer-open',open);$('compose-backdrop').hidden=!open;$('mobile-order-toggle').setAttribute('aria-expanded',String(open));}
$('mobile-order-toggle').onclick=()=>setComposer(!document.body.classList.contains('composer-open'));$('mobile-order-close').onclick=()=>setComposer(false);$('compose-backdrop').onclick=()=>setComposer(false);document.addEventListener('keydown',e=>{if(e.key==='Escape')setComposer(false);});
function setView(view,updateHash=false){
  const anchors = {'agv-info':'agv-info',overview:'fleet-overview',vehicles:'vehicles',tracking:'dispatch-flow',stations:'station-control',api:'api-traffic',catalog:'api-catalog',history:'tasks',notes:'project-notes',models:'models'};
  if (!Object.hasOwn(anchors,view) || (view==='agv-info' && role!=='agv') || ((view==='models'||view==='vehicles') && role==='agv')) view='overview';
  if(role==='rcs'){
    const navRcs=document.querySelector('.app-nav [data-service="rcs"]');
    const navAgv=document.querySelector('.app-nav [data-service="agv"]');
    if(navRcs&&navAgv){
      if(view==='vehicles'){navRcs.removeAttribute('aria-current');navAgv.setAttribute('aria-current','page');}
      else{navAgv.removeAttribute('aria-current');navRcs.setAttribute('aria-current','page');}
    }
  }
  setComposer(false);$('mobile-order-toggle').hidden=view!=='overview'||role==='agv';
  document.querySelectorAll('[role="tabpanel"]').forEach(p=>{
    const show=p.id==='view-'+view;
    const wasHidden=p.hidden;
    p.hidden=!show;
    if(show&&wasHidden&&window.UiMotion)window.UiMotion.animateEnter(p,{y:5,duration:0.18});
  });
  document.querySelectorAll('[data-view]').forEach(button=>{
    const active = button.dataset.view===view;
    button.setAttribute('aria-selected',String(active));
    button.tabIndex = active ? 0 : -1;
    button.id = 'tab-' + button.dataset.view;
    document.getElementById(button.getAttribute('aria-controls'))?.setAttribute('aria-labelledby',button.id);
  });
  if(updateHash){history.replaceState(null,'','#'+anchors[view]);window.scrollTo({top:0,behavior:'instant'});}
  if(view==='models')showModelLibrary(location.hash);
}
function viewForHash(){
  const hash=location.hash;
  if(hash==='#models'||hash.startsWith('#models/'))return setView('models');
  if (hash==='#vehicles') return setView('vehicles');
  if (hash==='#agv-info') return setView('agv-info');
  if (hash==='#rcs-queries') return setView('api');
  if (hash.startsWith('#api-catalog')) return setView('catalog');
  if (['#dispatch-flow','#workflow-control','#current-jobs'].includes(hash)) return setView('tracking');
  if (hash==='#road-traffic') return setView('stations');
  setView(/notes|todo/.test(hash)?'notes':/api-/.test(hash)?'api':/station|auto-yield/.test(hash)?'stations':/tasks|events/.test(hash)?'history':'overview');
}
document.querySelector('[data-view=agv-info]').hidden=role!=='agv';
document.querySelector('[data-view=vehicles]').hidden=role==='agv';
document.querySelector('[data-view=models]').hidden=role==='agv';
const workbenchTabs = [...document.querySelectorAll('[data-view]:not([hidden])')];
workbenchTabs.forEach((button,index)=>{
  button.onclick=()=>setView(button.dataset.view,true);
  button.addEventListener('keydown',event=>{
    const offset = event.key==='ArrowRight' ? 1 : event.key==='ArrowLeft' ? -1 : 0;
    if (!offset && event.key!=='Home' && event.key!=='End') return;
    event.preventDefault();
    const next = event.key==='Home' ? 0 : event.key==='End' ? workbenchTabs.length-1
      : (index+offset+workbenchTabs.length)%workbenchTabs.length;
    setView(workbenchTabs[next].dataset.view,true);
    workbenchTabs[next].focus();
  });
});
$('order-tracking').onclick=()=>setView('tracking',true);
window.addEventListener('hashchange',viewForHash);viewForHash();
function trackTask(id){setComposer(false);trackedTask=id;const task=snapshot?.rcs?.tasks?.find(t=>t.id===id);if(task){renderConsole(snapshot);renderRoads(snapshot);if(typeof syncWorkflowForTask==='function')syncWorkflowForTask(id,task.job_id,task);}}
$('flow-task').onchange=()=>trackTask($('flow-task').value);
function shortTime(ms){return ms?labTime(ms).slice(11,23):'尚未發生';}
function renderConsole(s){
  const tasks=s.rcs?.tasks||[],ordered=[...tasks].reverse();
  if(!trackedTask)trackedTask=(ordered.find(t=>t.kind!=='YIELD'&&!['COMPLETED','CANCELED','FAILED','INTERRUPTED'].includes(t.status))||ordered.find(t=>t.kind!=='YIELD')||ordered[0])?.id||null;
  const g=s.rcs?.roads?.graph;
  const key=(g?.version_id||0)+':'+(g?.revision||0)+':'+ordered.map(t=>t.id).join('|');
  if(key!==consoleTasksKey){consoleTasksKey=key;$('flow-task').replaceChildren();ordered.forEach(t=>{const o=document.createElement('option');o.value=t.id;o.textContent=taskKindLabel(t.kind,t.job_id,t.charge_move)+' '+stationDisplayName(t.from)+' → '+stationDisplayName(t.to)+' · '+t.id;$('flow-task').append(o);});}
  $('flow-task').value=trackedTask||'';
  const t=tasks.find(t=>t.id===trackedTask);
  const subtask=t?.kind==='MOVE'&&Boolean(t.job_id);
  $('flow-route').replaceChildren();
  if(t){$('flow-route').className='kind-inline-row';$('flow-route').append(taskKindPill(t.kind,t.job_id,t.charge_move),document.createTextNode(stationDisplayName(t.from)+' → '+stationDisplayName(t.to)));}
  else{$('flow-route').className='';$('flow-route').textContent='尚未建立任務';}
  $('flow-status').textContent=t?(t.wait_reason?'等待進站':labels[t.status]||t.status):'等待下單';
  $('flow-status').className='badge '+(t?.status||'');
  $('flow-car').textContent=t?.assigned_vehicle?'指派給 '+t.assigned_vehicle:t?.requested_vehicle?'等待指派 '+t.requested_vehicle:'尚未指派車輛';
  $('flow-id').textContent=t?t.id+' · '+labTime(t.created_at).slice(0,10):'';
  const steps=[['① RCS 已建單',t?.created_at],['② RCS 已派發',t?.timing?.dispatched_at],['③ 車端已接單',t?.timing?.accepted_at],[subtask?'④ 移動子任務到站':'④ 執行完成',t?.timing?.completed_at]];
  const firstMissing=steps.findIndex(step=>!step[1]);$('flow-steps').replaceChildren();
  steps.forEach(([label,at],i)=>{const step=document.createElement('div');step.className='flow-step'+(at?' done':t&&i===firstMissing&&!['CANCELED','FAILED','INTERRUPTED'].includes(t.status)?' current':'');const name=document.createElement('b');name.textContent=label;const time=document.createElement('small');time.textContent=at?shortTime(at):t?'等待中':'—';step.append(name,time);$('flow-steps').append(step);});
  let note='提出任務需求後，RCS 建立任務，再選車派發；這裡顯示實際回報時間。';
  if(t){
    if(t.dispatch_issue)note=t.phase+' · '+t.note;
    else if(t.wait_reason)note=t.wait_reason;
    else if(t.status==='QUEUED')note=s.rcs?.auto_dispatch?'RCS 已保存任務，等待可用車輛'+(t.requested_vehicle?' '+t.requested_vehicle:'')+'。':'RCS 已保存任務；目前暫停新任務派發，尚未交給車端。';
    else if(t.status==='DISPATCHING')note='RCS 正在把任務交給 '+t.assigned_vehicle+'，等待車端確認接單。';
    else if(t.status==='RUNNING')note=(t.assigned_vehicle||'車端')+' 已接受任務 · '+t.phase+' · '+t.progress+'%';
    else if(t.status==='COMPLETED')note=subtask?'RCS 已確認車輛到站，取放料結果由 WCS 作業流程確認。':'任務已完成，RCS 已收到車端回報。';
    else note=(labels[t.status]||t.status)+' · '+(t.note||t.phase);
    if(t.parent_task)note+=' 原任務：'+t.parent_task;
    if(subtask)note+=' 所屬作業：'+t.job_id;
  }
  $('flow-note').textContent=note;$('flow-note').className='flow-note'+(t?.wait_reason||['CANCELED','FAILED','INTERRUPTED'].includes(t?.status)?' warning':'');
  const flowEventsEl=$('flow-events'),flowEventsCount=$('flow-events-count');
  if(flowEventsEl){
    flowEventsEl.replaceChildren();
    const allEv=s.rcs?.events||[];
    const relatedIds=new Set();
    if(t){
      relatedIds.add(t.id);
      if(t.parent_task)relatedIds.add(t.parent_task);
      tasks.filter(x=>x.parent_task===t.id).forEach(x=>relatedIds.add(x.id));
    }
    const matched=t?allEv.filter(e=>relatedIds.has(e.task_id)||(e.message&&e.message.includes(t.id))).slice(0,15):[];
    if(flowEventsCount)flowEventsCount.textContent=t?`相關 ${matched.length} 筆`:'';
    matched.forEach(e=>{
      const row=document.createElement('div');row.className='flow-event-item';
      const b=document.createElement('b');b.textContent=e.message||'';
      const sm=document.createElement('small');sm.textContent=labTime(e.at)+' · '+e.task_id+(e.vehicle_id?' · '+e.vehicle_id:'');
      row.append(b,sm);flowEventsEl.append(row);
    });
    if(!matched.length){
      const p=document.createElement('p');p.className='sub';p.textContent=t?'目前即時緩衝中尚無此任務的事件紀錄，可至「歷史與日誌」查該日完整日誌。':'點選左側任務後顯示本單相關事件。';flowEventsEl.append(p);
    }
  }
  $('current-jobs').replaceChildren();
  const allWcs=(typeof workflowSnapshot!=='undefined'&&Array.isArray(workflowSnapshot?.jobs)?workflowSnapshot.jobs:[]);
  const recentWcs=[...allWcs].sort((a,b)=>(b.created_at||0)-(a.created_at||0)).slice(0,15);
  const wcsById=new Map(recentWcs.map(j=>[j.id,j]));
  const childrenByJob=new Map();
  const attachedTaskIds=new Set();
  for(const job of recentWcs){
    const kids=ordered.filter(t=>t.job_id===job.id||(Array.isArray(job.task_ids)&&job.task_ids.includes(t.id)))
      .sort((a,b)=>(a.created_at||0)-(b.created_at||0));
    if(kids.length){
      childrenByJob.set(job.id,kids);
      kids.forEach(k=>attachedTaskIds.add(k.id));
    }
  }
  const standaloneRcs=[...ordered]
    .filter(t=>!attachedTaskIds.has(t.id)&&!(t.job_id&&wcsById.has(t.job_id)))
    .sort((a,b)=>(b.created_at||0)-(a.created_at||0))
    .slice(0,15);
  const combined=[
    ...recentWcs.map(job=>({kind:'wcs',at:job.created_at||0,active:!['COMPLETED','CANCELED'].includes(job.status),job})),
    ...standaloneRcs.map(task=>({kind:'rcs',at:task.created_at||0,active:!['COMPLETED','CANCELED','FAILED','INTERRUPTED'].includes(task.status),task})),
  ].sort((a,b)=>(b.active-a.active)||(b.at-a.at)).slice(0,20);

  combined.forEach(entry=>{
    if(entry.kind==='wcs'){
      const job=entry.job;
      const kids=childrenByJob.get(job.id)||[];
      const isActive=!['COMPLETED','CANCELED'].includes(job.status);
      const isSel=typeof selectedWorkflow!=='undefined'&&selectedWorkflow===job.id;
      const wrap=document.createElement('div');
      wrap.className='job-group'+(kids.length?' has-subtasks':'');
      const b=document.createElement('button');
      b.type='button';
      b.className='job-card'+(isSel?' selected':'')+(isActive?' active':'')+(job.status==='WAITING'?' waiting':'');
      b.dataset.wcsJob=job.id;
      b.setAttribute('aria-pressed',String(isSel));
      const main=document.createElement('div');main.className='job-card-main';
      const title=document.createElement('div');title.className='job-card-title';
      const pillEl=document.createElement('span');
      pillEl.className='kind-pill '+(job.status==='WAITING'||job.status==='INTERRUPTED'||job.status==='CANCELING'?'kind-wcs-wait':'kind-transport');
      pillEl.textContent=job.status==='COMPLETED'?'搬運':job.status==='CANCELED'?'搬運':job.status==='INTERRUPTED'?'WCS 待確認':job.status==='CANCELING'?'WCS 取消中':job.status==='WAITING'?'WCS 等待中':'搬運';
      title.append(pillEl);
      const route=document.createElement('strong');route.textContent=stationDisplayName(job.from)+' → '+stationDisplayName(job.to);
      title.append(route);
      const sub=document.createElement('small');sub.className='job-card-sub';
      const actorTxt=(job.created_by?' · 提出 '+job.created_by:'')+(job.canceled_by?' · 取消 '+job.canceled_by:'');
      const detailTxt=job.status==='CANCELED'?(job.cancel_reason||'已取消'):job.status==='COMPLETED'?'移動與設備交接已完成':(job.wait_reason||'');
      sub.textContent=job.id+' · '+shortTime(job.created_at)+actorTxt+(detailTxt?' · '+detailTxt:'');
      main.append(title,sub);
      const meta=document.createElement('div');meta.className='job-card-meta';
      const car=document.createElement('span');car.className='job-vehicle';car.textContent=job.vehicle_id||'尚未派車';
      const st=document.createElement('span');st.className='badge '+(job.status||'WAITING');
      st.textContent=job.status==='CANCELED'?'已取消':job.status==='COMPLETED'?'已完成':job.status==='INTERRUPTED'?'待人工確認':job.status==='CANCELING'?'取消中':job.status==='WAITING'?'等待條件':'執行中';
      const stepLbl=document.createElement('span');stepLbl.className='job-progress';
      stepLbl.textContent=job.status==='COMPLETED'?'100%':((typeof workflowSteps!=='undefined'&&workflowSteps[job.step])||job.step||'');
      meta.append(car,st,stepLbl);
      if(isActive&&!job.cancel_requested_at&&role!=='agv'){
        const cancelBtn=document.createElement('span');
        cancelBtn.className='job-cancel-btn';cancelBtn.role='button';cancelBtn.tabIndex=0;
        cancelBtn.title='取消整張 WCS 作業（'+job.id+'）';cancelBtn.textContent='取消';
        const doCancel=async e=>{
          e.stopPropagation();e.preventDefault();
          try{
            await api('/api/jobs/'+encodeURIComponent(job.id)+'/cancel',{reason:'操作員從任務追蹤左側清單取消'});
            message('已送出 WCS 作業取消要求：'+job.id);
            if(typeof refreshWorkflow==='function')await refreshWorkflow();
          }catch(err){message('取消失敗：'+err.message,true);}
        };
        cancelBtn.onclick=doCancel;
        cancelBtn.onkeydown=e=>{if(e.key==='Enter'||e.key===' ')doCancel(e);};
        meta.append(cancelBtn);
      }
      b.append(main,meta);
      b.onclick=()=>{
        if(typeof trackWorkflow==='function')trackWorkflow(job.id);
        if(kids.length)trackTask(kids[kids.length-1].id);
        if(snapshot)renderConsole(snapshot);
      };
      wrap.append(b);
      if(kids.length){
        const subBox=document.createElement('div');
        subBox.className='job-subtasks';
        kids.forEach((child,idx)=>{
          const cb=document.createElement('button');
          cb.type='button';
          cb.className='job-subtask-chip'+(trackedTask===child.id?' selected':'');
          const legName=idx===0?'取料移動':idx===1?'放料移動':'移動 #'+(idx+1);
          cb.innerHTML='';
          const l1=document.createElement('span');l1.className='subtask-label';
          l1.textContent='↳ '+legName+' · '+stationDisplayName(child.from)+' → '+stationDisplayName(child.to);
          const l2=document.createElement('span');l2.className='subtask-meta';
          l2.textContent=child.id+' · '+(labels[child.status]||child.status)+' '+child.progress+'%';
          cb.append(l1,l2);
          cb.onclick=e=>{
            e.stopPropagation();
            if(typeof trackWorkflow==='function')trackWorkflow(job.id);
            trackTask(child.id);
          };
          subBox.append(cb);
        });
        wrap.append(subBox);
      }
      $('current-jobs').append(wrap);
      return;
    }
    const task=entry.task;
    const isActive=!['COMPLETED','CANCELED','FAILED','INTERRUPTED'].includes(task.status);
    const b=document.createElement('button');
    b.type='button';
    b.className='job-card'+(trackedTask===task.id?' selected':'')+(isActive?' active':'')+(task.wait_reason?' waiting':'');
    b.dataset.task=task.id;
    b.setAttribute('aria-pressed',String(trackedTask===task.id));
    const main=document.createElement('div');main.className='job-card-main';
    const title=document.createElement('div');title.className='job-card-title';
    title.append(taskKindPill(task.kind,task.job_id,task.charge_move));
    if(task.priority==='URGENT'){const pri=document.createElement('span');pri.className='badge URGENT';pri.textContent='急單';title.append(pri);}
    const route=document.createElement('strong');route.textContent=stationDisplayName(task.from)+' → '+stationDisplayName(task.to);
    title.append(route);
    const sub=document.createElement('small');sub.className='job-card-sub';
    const rActor=(task.created_by?' · 提出 '+task.created_by:'')+(task.canceled_by?' · 取消 '+task.canceled_by:'');
    sub.textContent=task.id+' · '+shortTime(task.created_at)+rActor+(task.wait_reason?' · '+task.wait_reason:'');
    main.append(title,sub);
    const meta=document.createElement('div');meta.className='job-card-meta';
    const car=document.createElement('span');car.className='job-vehicle';car.textContent=task.assigned_vehicle||'尚未派車';
    const st=document.createElement('span');st.className='badge '+(task.status||'');st.textContent=task.wait_reason?'等待進站':(labels[task.status]||task.status);
    const pct=document.createElement('span');pct.className='job-progress';pct.textContent=task.progress+'%';
    meta.append(car,st,pct);
    if(isActive&&role!=='agv'){
      const cancelBtn=document.createElement('span');
      cancelBtn.className='job-cancel-btn';
      cancelBtn.role='button';
      cancelBtn.tabIndex=0;
      cancelBtn.title='取消此任務（'+task.id+'）';
      cancelBtn.textContent='取消';
      const doCancel=async e=>{
        e.stopPropagation();
        e.preventDefault();
        try{
          await api('/api/cancel/'+encodeURIComponent(task.id),{});
          message('已取消任務：'+task.id);
          await pollOnce();
        }catch(err){message('取消失敗：'+err.message,true);}
      };
      cancelBtn.onclick=doCancel;
      cancelBtn.onkeydown=e=>{if(e.key==='Enter'||e.key===' ')doCancel(e);};
      meta.append(cancelBtn);
    }
    b.append(main,meta);
    b.onclick=()=>{trackTask(task.id);};
    $('current-jobs').append(b);
  });
  if(!combined.length){const p=document.createElement('p');p.className='sub';p.textContent=s.rcs?'還沒有任務，從「即時調度」頁左側提出第一張搬運需求。':'等待 RCS 連線。';$('current-jobs').append(p);}
}
document.addEventListener('workflow-snapshot',()=>{if(typeof snapshot!=='undefined'&&snapshot)renderConsole(snapshot);});
