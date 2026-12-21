let selectedWorkflow=null,workflowSnapshot=null,lastWorkflowTask=null,nonWcsTaskNotice='';
const workflowSteps={WAIT_SOURCE:'來源就緒',RESERVE:'保留用車',TO_SOURCE:'前往取料',PICK:'取料握手',WAIT_DEST:'目的地就緒',TO_DEST:'送往終點',DROP:'放料握手',RELEASE:'解除用車',DONE:'完成'};
function trackWorkflow(id){selectedWorkflow=id;refreshWorkflow();}
function syncWorkflowForTask(taskId,jobId,taskObj){
  if(!taskId)return;
  const match=workflowSnapshot?.jobs?.find(j=>j.id===taskId||(jobId&&j.id===jobId)||(Array.isArray(j.task_ids)&&j.task_ids.includes(taskId)));
  if(match){
    nonWcsTaskNotice='';
    if(selectedWorkflow!==match.id){selectedWorkflow=match.id;lastWorkflowTask=taskId;}
    if(workflowSnapshot)renderWorkflow(workflowSnapshot);
    return;
  }
  const kLabel=taskObj&&typeof taskKindLabel==='function'?taskKindLabel(taskObj.kind,taskObj.job_id,taskObj.charge_move):'非搬運任務';
  nonWcsTaskNotice='目前點選的 RCS 任務（'+taskId+'）為「'+kLabel+'」，不經過 WCS 搬運流程；以下維持顯示原選取的搬運作業。';
  if(workflowSnapshot)renderWorkflow(workflowSnapshot);
}
function wfMatchesFilter(j){
  const dateVal=$('workflow-date')?.value||'';
  if(dateVal&&labTime(j.created_at).slice(0,10)!==dateVal)return false;
  const st=$('workflow-filter-status')?.value||'all';
  if(st==='active'&&['COMPLETED','CANCELED','FAILED','INTERRUPTED'].includes(j.status))return false;
  if(st==='completed'&&j.status!=='COMPLETED')return false;
  if(st==='problem'&&!['CANCELED','FAILED','INTERRUPTED'].includes(j.status))return false;
  const q=($('workflow-search')?.value||'').trim().toLowerCase();
  if(q){
    const hay=[j.id,j.from,j.to,j.vehicle_id,j.status,j.wait_reason].join(' ').toLowerCase();
    if(!hay.includes(q))return false;
  }
  return true;
}
function renderWorkflow(v){
  const attention=$('workflow-attention');if(attention){const a=v.attention;attention.hidden=!a?.summary?.total;attention.textContent=a?'待人工處理／核對中 '+a.summary.total+' 張（紅 '+a.summary.critical+' ／ 黃 '+a.summary.warning+'）→ 到 WCS 處理清單':'';}
  workflowSnapshot=v;const allList=v.jobs||[];const list=allList.filter(wfMatchesFilter);const select=$('workflow-job');
  const countEl=$('workflow-match-count');if(countEl)countEl.textContent='符合 '+list.length+' / '+allList.length+' 筆';
  const previous=selectedWorkflow||select.value;
  const key=list.map(j=>j.id).join('|');
  if(select.dataset.ids!==key){
    select.replaceChildren();
    if(!list.length){const o=document.createElement('option');o.value='';o.textContent=allList.length?'無符合篩選條件的作業':'尚無作業';select.append(o);}
    [...list].reverse().forEach(j=>{const o=document.createElement('option');o.value=j.id;const stamp=j.created_at?labTime(j.created_at).slice(5,16)+' · ':'';o.textContent=stamp+j.from+' → '+j.to+' · '+j.id;select.append(o);});
    select.dataset.ids=key;
  }
  selectedWorkflow=list.some(j=>j.id===previous)?previous:list[list.length-1]?.id||null;select.value=selectedWorkflow||'';
  const wcsLight=$('wcs-light'),ecsLight=$('ecs-light');
  if(wcsLight){wcsLight.hidden=role==='agv';wcsLight.className=v.storage_error?'offline':'online';wcsLight.textContent=v.storage_error?'WCS 儲存異常':'WCS 已連線';}
  if(ecsLight){ecsLight.hidden=role==='agv';const ecsOk=Boolean(v.equipment)&&!v.equipment_error&&!v.equipment?.storage_error;ecsLight.className=ecsOk?'online':'offline';ecsLight.textContent=ecsOk?'ECS 已連線':'ECS 未連線';}
  $('workflow-status').textContent=v.storage_error?'WCS 儲存異常：'+v.storage_error:v.equipment_error?'ECS 未連線：'+v.equipment_error:v.equipment?.storage_error?'ECS 儲存異常：'+v.equipment.storage_error:'WCS 已連線 · ECS '+(v.equipment?'已連線':'未連線')+' · '+allList.length+' 張作業';
  const detail=$('workflow-detail');const historyOpen=detail.querySelector('details')?.open;detail.replaceChildren();
  let activeNotice=nonWcsTaskNotice;
  if(!activeNotice&&typeof trackedTask==='string'&&trackedTask&&snapshot?.rcs?.tasks){
    const curTask=snapshot.rcs.tasks.find(t=>t.id===trackedTask);
    const hasWcs=curTask&&allList.some(j=>j.id===curTask.id||(curTask.job_id&&j.id===curTask.job_id)||(Array.isArray(j.task_ids)&&j.task_ids.includes(curTask.id)));
    if(curTask&&!hasWcs){
      const kLabel=typeof taskKindLabel==='function'?taskKindLabel(curTask.kind,curTask.job_id,curTask.charge_move):'非搬運任務';
      activeNotice='目前追蹤的 RCS 任務（'+curTask.id+'）為「'+kLabel+'」，不經過 WCS／ECS 取放料流程；以下獨立顯示最近一筆 WCS 搬運作業。';
    }
  }
  if(activeNotice){const note=document.createElement('p');note.className='sub workflow-non-wcs-note';note.textContent=activeNotice;detail.append(note);}
  const j=list.find(j=>j.id===selectedWorkflow);if(!j){const empty=document.createElement('p');empty.className='sub';empty.textContent='選擇「整張搬運作業」下單後，在此追蹤設備等待與車輛任務。';detail.append(empty);return;}
  const child=j.task_ids[j.task_ids.length-1];if(child&&child!==lastWorkflowTask){lastWorkflowTask=child;if(typeof trackedTask==='undefined'||trackedTask!==child)trackTask(child);}
  const title=document.createElement('h3');title.className='kind-inline-row';if(typeof taskKindPill==='function')title.append(taskKindPill('TRANSPORT',null,false));title.append(document.createTextNode(j.from+' → '+j.to+' · '+(j.paused?'流程暫停':j.status==='COMPLETED'?'作業完成':j.status==='CANCELED'?'已取消':j.status==='RESUMING'?'接續核對中':j.status==='RECOVERING'?'人工復歸中':j.status==='CANCELING'?'取消中':j.status==='INTERRUPTED'?'待人工確認':(j.status==='WAITING'?'等待：':'')+(workflowSteps[j.step]||j.step))));detail.append(title);
  const stages=document.createElement('div');stages.className='workflow-stages';const current=Object.keys(workflowSteps).indexOf(j.step);Object.entries(workflowSteps).forEach(([key,label],i)=>{const e=document.createElement('span');e.className='workflow-stage'+(key===j.step?(['CANCELED','INTERRUPTED'].includes(j.status)?' stopped':' current'):i<current?' done':'');e.textContent=label;stages.append(e);});detail.append(stages);
  const info=document.createElement('p');info.textContent='整張作業用車：'+(j.vehicle_id||'尚未指派')+' ｜ '+(j.status==='INTERRUPTED'?'載貨與交接結果待人工確認':j.loaded?'WCS 最近紀錄：模擬已取料':'WCS 最近紀錄：模擬未載貨');detail.append(info);
  if(j.alarm){const a=j.alarm,p=document.createElement('p');p.className='workflow-wait';p.textContent='異常：'+a.owner+' ／ '+a.code+' ／ '+a.station+' ／ '+labTime(a.occurred_at)+' — '+a.message;detail.append(p);}
  if(j.wait_deadline_at){const p=document.createElement('small');p.textContent='WCS 本步等待期限：'+labTime(j.wait_deadline_at)+'；流程暫停仍計時。';detail.append(p);}
  if(j.wait_reason){const p=document.createElement('p');p.className='workflow-wait';p.textContent=j.wait_reason;detail.append(p);}
  if(!['COMPLETED','CANCELED','CANCELING','RECOVERING','RESUMING','INTERRUPTED'].includes(j.status)){const b=document.createElement('button');b.type='button';b.className='button';b.textContent=j.paused?'繼續流程':'暫停後續步驟';b.onclick=async()=>{try{await api('/api/jobs/'+encodeURIComponent(j.id)+'/pause',{paused:!j.paused});await refreshWorkflow();}catch(e){$('workflow-status').textContent=e.message;}};detail.append(b);}
  if(j.cancel_requested_at){const state=document.createElement('div');state.className='workflow-cancel-state';const label=document.createElement('strong');label.textContent='取消處理：'+({REQUESTED:'已提出要求',STOPPING:'正在協調停止',VERIFYING:'確認最終結果',MANUAL_REVIEW:'待人工對帳',DONE:'已取消',MANUALLY_RESOLVED:'人工確認已結案',TOO_LATE:'交接已完成，未撤銷'}[j.cancel_phase]||'處理中');state.append(label);const stamp=document.createElement('small');stamp.textContent='提出 '+labTime(j.cancel_requested_at)+(j.canceled_at?' ／ 取消確認 '+labTime(j.canceled_at):'');state.append(stamp);if(j.cancel_reason){const reason=document.createElement('small');reason.textContent='原因：'+j.cancel_reason;state.append(reason);}detail.append(state);}
  if(!['COMPLETED','CANCELED'].includes(j.status)&&!j.cancel_requested_at){const b=document.createElement('button');b.type='button';b.className='button danger workflow-cancel-button';b.textContent='取消整張作業';b.onclick=async()=>{b.disabled=true;try{await api('/api/jobs/'+encodeURIComponent(j.id)+'/cancel',{reason:'操作員從介接入口／調度頁取消整張作業'});await refreshWorkflow();}catch(e){$('workflow-status').textContent=e.message;b.disabled=false;}};detail.append(b);}
  if(j.status==='INTERRUPTED'&&!j.cancel_requested_at&&['WAIT_SOURCE','WAIT_DEST','PICK','DROP'].includes(j.step)){const a=document.createElement('a');a.className='button primary';a.href='http://127.0.0.1:8215/?job='+encodeURIComponent(j.id)+'#jobs';a.textContent='到 WCS 確認異常後繼續';detail.append(a);}
  if(j.continuations?.length){const a=j.continuations.at(-1),p=document.createElement('p');p.textContent='人工接續：'+({DONE:'已接續',BLOCKED:'核對未通過',REQUESTED:'已保存確認',VERIFYING:'核對中'}[a.state]||a.state)+' ／ '+a.confirmation.operator+' ／ '+a.confirmation.note;detail.append(p);}
  if(j.status==='INTERRUPTED'&&j.cancel_requested_at){const a=document.createElement('a');a.className='button primary';a.href='http://127.0.0.1:8215/?job='+encodeURIComponent(j.id)+'#jobs';a.textContent='到 WCS 人工確認與復歸';detail.append(a);}
  if(j.recovery){const p=document.createElement('p');p.textContent='人工復歸：'+({DONE:'已完成',BLOCKED:'尚未完成',REQUESTED:'已保存確認',VERIFYING:'核對中'}[j.recovery.state]||j.recovery.state)+' ／ 處理人：'+j.recovery.confirmation.operator+' ／ '+j.recovery.confirmation.note;detail.append(p);}
  const tasks=document.createElement('small');tasks.textContent='RCS 子任務：'+(j.task_ids.join('、')||'尚未建立；車已在站點時可省略原地移動');detail.append(tasks);
  const history=document.createElement('details');history.open=!!historyOpen;const summary=document.createElement('summary');summary.textContent='流程時間點（台北時間）';history.append(summary);j.events.forEach(e=>{const p=document.createElement('small');p.textContent=labTime(e.at)+' · '+e.message;history.append(p);});detail.append(history);
}
async function refreshWorkflow(){
  if(role==='agv'){if($('wcs-light'))$('wcs-light').hidden=true;if($('ecs-light'))$('ecs-light').hidden=true;return;}
  try{const v=await api('/api/workflow');renderWorkflow(v);document.dispatchEvent(new CustomEvent('workflow-snapshot',{detail:v}));}
  catch(e){
    $('workflow-status').textContent='WCS 服務未連線：'+e.message;
    if($('wcs-light')){$('wcs-light').className='offline';$('wcs-light').textContent='WCS 離線';}
    if($('ecs-light')){$('ecs-light').className='offline';$('ecs-light').textContent='ECS 未知';}
  }
}
$('workflow-job').onchange=()=>{nonWcsTaskNotice='';selectedWorkflow=$('workflow-job').value;if(workflowSnapshot)renderWorkflow(workflowSnapshot);};
const rerenderWf=()=>{if(workflowSnapshot)renderWorkflow(workflowSnapshot);};
if($('workflow-date'))$('workflow-date').onchange=rerenderWf;
if($('workflow-search'))$('workflow-search').oninput=rerenderWf;
if($('workflow-filter-status'))$('workflow-filter-status').onchange=rerenderWf;
if($('workflow-date-today'))$('workflow-date-today').onclick=()=>{if($('workflow-date'))$('workflow-date').value=labTime(Date.now()).slice(0,10);rerenderWf();};
if($('workflow-date-clear'))$('workflow-date-clear').onclick=()=>{if($('workflow-date'))$('workflow-date').value='';if($('workflow-search'))$('workflow-search').value='';if($('workflow-filter-status'))$('workflow-filter-status').value='all';rerenderWf();};
async function pollWorkflow(){await refreshWorkflow();if(role!=='agv')setTimeout(pollWorkflow,1000);}pollWorkflow();
