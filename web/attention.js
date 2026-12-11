let attentionPolicyReady=false,attentionKey='',attentionLogsKey='';
const attentionNames={WAITING:'未達提醒門檻',WARNING:'黃色提醒',CRITICAL:'紅色提醒'};
const noticeKindNames={NOTIFY:'首次通知',ESCALATE:'逾時升級',CLAIM:'人員接手',RELEASE:'釋放接手',TEST:'測試通知'};
function ageText(ms){let seconds=Math.floor(ms/1000);const days=Math.floor(seconds/86400);seconds%=86400;const hours=Math.floor(seconds/3600);seconds%=3600;const minutes=Math.floor(seconds/60);return(days?days+' 天 ':'')+(hours?hours+' 時 ':'')+minutes+' 分 '+seconds%60+' 秒';}
function showAttentionJob(id){el('job-search').value=id;el('job-filter').value='all';jobKey='';renderJobs();setPanel('jobs',true);}
function renderAttention(){
  if(service!=='wcs')return;const a=snapshot?.attention;if(!a)return;
  el('attention-count').textContent=a.summary.total?'（'+a.summary.total+'）':'';
  const banner=el('attention-banner');banner.hidden=!a.summary.total;banner.dataset.severity=a.summary.critical?'CRITICAL':a.summary.warning?'WARNING':'WAITING';
  el('attention-banner-text').textContent='待處理／核對中 '+a.summary.total+' 張 · 紅色 '+a.summary.critical+' · 黃色 '+a.summary.warning+(a.summary.claimed?' · 已接手 '+a.summary.claimed:'');
  el('attention-fresh').textContent='查詢時間 '+time(a.checked_at)+(a.rcs_error?' · RCS 無法確認資源：'+a.rcs_error:' · 資源依本次 RCS 查詢結果');
  el('attention-summary').textContent='共 '+a.summary.total+' 張 · 黃色 '+a.summary.warning+' · 紅色 '+a.summary.critical+' · 已接手 '+(a.summary.claimed||0)+'；'+(a.notification==='webhook_and_workbench'?'已啟用外部 Webhook 通知':'目前僅工作台內提醒（可於下方設定 Webhook）')+'，不自動解除資源。';
  if(!attentionPolicyReady){
    el('attention-warning-min').value=a.policy.warning_ms/60000;
    el('attention-critical-min').value=a.policy.critical_ms/60000;
    if(el('attention-primary-assignee'))el('attention-primary-assignee').value=a.policy.primary_assignee||'';
    if(el('attention-escalation-assignee'))el('attention-escalation-assignee').value=a.policy.escalation_assignee||'';
    if(el('attention-webhook-url'))el('attention-webhook-url').value=a.policy.webhook_url||'';
    attentionPolicyReady=true;
  }
  const query=el('attention-search').value.trim().toLowerCase(),level=el('attention-level').value;
  const items=a.items.filter(i=>(level==='ALL'||i.severity===level)&&[i.job_id,i.vehicle_id,i.station,i.reason,i.alarm?.code,i.claim?.operator].join(' ').toLowerCase().includes(query));
  el('attention-matches').textContent='符合 '+items.length+' 張，依等待最久排序';
  const key=JSON.stringify(items.map(({waiting_ms,resources,...i})=>({...i,resources:{...resources,checked_at:undefined}})));
  if(key!==attentionKey){attentionKey=key;const list=el('attention-list');list.replaceChildren();
    if(!items.length)empty(list,a.summary.total?'沒有符合篩選條件的作業。':'目前沒有待人工確認的作業。');
    for(const item of items){
      const card=txt('article','',list,'attention-card');card.dataset.attentionJob=item.job_id;card.dataset.severity=item.severity;
      const head=txt('div','',card,'service-job-head'),identity=txt('div','',head);txt('h3',item.from+' → '+item.to,identity);txt('span',item.job_id,identity,'mono');
      const badges=txt('div','',head,'job-badges');txt('strong',attentionNames[item.severity],badges,'attention-level');pill(badges,item.status);
      const age=txt('div','',card,'attention-wait');txt('strong','',age,'attention-age');txt('span','首次待確認 '+time(item.attention_since),age);
      if(item.claim){
        txt('div','已由 '+item.claim.operator+' 接手處理（'+time(item.claim.claimed_at)+(item.claim.note?' · '+item.claim.note:'')+'）',card,'job-context');
      }else{
        txt('div','尚未有人接手處理',card,'job-context');
      }
      txt('div',(item.alarm?item.alarm.owner+' · '+item.alarm.code+' · ':'')+(item.reason||'請查看作業紀錄確認原因'),card,'job-wait interrupted');
      txt('div','關聯設備：'+(stationNames[item.station]||item.station)+' ／ 原用車：'+(item.vehicle_id||'尚未指派')+' ／ 載貨紀錄：'+(item.loaded?'已取料':'未記錄有貨，仍需核對現場'),card,'job-context');
      const resources=txt('div','',card,'attention-resources');
      if(!item.resources.known){txt('strong','目前保留無法確認，不代表已解除',resources);}
      else{
        const r=item.resources;txt('strong','RCS 目前保留：車輛 '+r.vehicle_locks.length+' 台 · 路徑 '+r.road_reservations.length+' 趟 · 點位 '+r.station_reservations.length+' 筆',resources);
        if(r.vehicle_locks.length)txt('div','用車：'+r.vehicle_locks.map(l=>l.vehicle_id).join('、'),resources);
        for(const road of r.road_reservations)txt('div','道路：'+road.vehicle_id+' · '+road.path.join(' → ')+' · '+road.task_id,resources);
        if(r.station_reservations.length)txt('div','預留點位：'+r.station_reservations.map(l=>l.node+'（'+l.vehicle_id+'）').join('、'),resources);
        txt('small','共用這些車輛／預約的後續任務可能等待；關聯設備不等於已確認被占用。',resources);
      }
      const actions=txt('div','',card,'attention-actions'),job=(snapshot.jobs||[]).find(j=>j.id===item.job_id);
      if(item.claim){
        const rel=txt('button','釋放接手',actions,'button');rel.type='button';
        rel.onclick=async()=>{
          rel.disabled=true;
          try{await api('/api/attention/claim',{job_id:item.job_id,operator:item.claim.operator,release:true});actionError='';}
          catch(e){actionError=e.message;}
          attentionKey='';await refresh();
        };
      }else{
        const cl=txt('button','接手處理',actions,'button');cl.type='button';
        cl.onclick=async()=>{
          const op=window.prompt('請輸入接手處理人姓名：',a.policy.primary_assignee||'');
          if(!op||!op.trim())return;
          const note=window.prompt('處理備註（選填）：','')||'';
          cl.disabled=true;
          try{await api('/api/attention/claim',{job_id:item.job_id,operator:op.trim(),note:note.trim(),release:false});actionError='';}
          catch(e){actionError=e.message;}
          attentionKey='';await refresh();
        };
      }
      if(item.kind==='v1'){
        txt('div','標準 v1：'+item.mission_code+' ／ 客戶 '+item.client_id,identity,'job-context');
        const view=txt('a','開啟新版人工確認',actions,'button primary');view.href='http://127.0.0.1:8215/v1-review#'+encodeURIComponent(item.job_id);
      }else{const view=txt('button','查看作業',actions,'button');view.type='button';view.onclick=()=>showAttentionJob(item.job_id);}
      if(job&&item.can_continue){const b=txt('button','確認異常後繼續',actions,'button primary');b.type='button';b.onclick=()=>openContinue(job);}
      if(job&&item.can_recover){const b=txt('button',job.recovery?'重試人工結案':'人工確認與模擬復歸',actions,'button primary');b.type='button';b.onclick=()=>openRecovery(job);}
      if(item.can_cancel){const b=txt('button','取消並進入結案流程',actions,'button danger');b.type='button';b.onclick=async()=>{b.disabled=true;try{await api('/api/jobs/'+encodeURIComponent(item.job_id)+'/cancel',{reason:'操作員從待人工確認清單提出取消並結案'});actionError='';}catch(e){actionError=e.message;}attentionKey='';jobKey='';await refresh();};}
      if(!['INTERRUPTED','ATTENTION_REQUIRED'].includes(item.status))txt('small','已提出處理，系統仍在核對；通過後才移出清單。',actions);
    }
  }
  for(const item of items){const node=[...el('attention-list').querySelectorAll('[data-attention-job]')].find(n=>n.dataset.attentionJob===item.job_id);if(node)node.querySelector('.attention-age').textContent='已等待 '+ageText(item.waiting_ms);}
  const logs=a.logs||[];
  if(el('attention-log-count'))el('attention-log-count').textContent=logs.length?'（最近 '+logs.length+' 筆）':'';
  const lk=JSON.stringify(logs);
  if(lk!==attentionLogsKey&&el('attention-logs')){
    attentionLogsKey=lk;
    const box=el('attention-logs');box.replaceChildren();
    if(!logs.length){empty(box,'目前尚無通知、接手或升級紀錄。');}
    else{
      for(const row of logs){
        const p=txt('div','',box,'job-context');
        const deliv=row.delivered===true?' · 已送達（'+row.delivery_note+'）':row.delivered===false?' · 送達失敗（'+row.delivery_note+'）':(row.delivery_note?' · '+row.delivery_note:'');
        p.textContent=time(row.at)+' · ['+(noticeKindNames[row.kind]||row.kind)+'] '+row.job_id+' · '+row.message+deliv;
      }
    }
  }
}
el('attention-search').oninput=()=>renderAttention();el('attention-level').onchange=()=>renderAttention();
el('attention-open').onclick=()=>setPanel('attention',true);
el('attention-policy-form').onsubmit=async event=>{
  event.preventDefault();const warning=Number(el('attention-warning-min').value)*60000,critical=Number(el('attention-critical-min').value)*60000;
  if(!Number.isInteger(warning)||!Number.isInteger(critical)||warning>=critical){el('attention-policy-result').textContent='紅色提醒時間必須大於黃色提醒時間。';return;}
  const button=event.currentTarget.querySelector('button[type="submit"]');button.disabled=true;
  try{
    await api('/api/attention/policy',{
      warning_ms:warning,
      critical_ms:critical,
      primary_assignee:(el('attention-primary-assignee')?.value||'').trim(),
      escalation_assignee:(el('attention-escalation-assignee')?.value||'').trim(),
      webhook_url:(el('attention-webhook-url')?.value||'').trim()
    });
    attentionPolicyReady=false;
    el('attention-policy-result').textContent='已保存，立即套用目前清單；不改變作業或資源。';
    await refresh();
  }catch(e){el('attention-policy-result').textContent=e.message;}finally{button.disabled=false;}
};
if(el('attention-test-webhook')){
  el('attention-test-webhook').onclick=async()=>{
    const b=el('attention-test-webhook');b.disabled=true;
    try{
      const r=await api('/api/attention/test-webhook',{});
      el('attention-policy-result').textContent=r.delivered?'測試通知已送達（'+r.delivery_note+'）':'測試通知失敗：'+r.delivery_note;
      await refresh();
    }catch(e){el('attention-policy-result').textContent=e.message;}finally{b.disabled=false;}
  };
}
