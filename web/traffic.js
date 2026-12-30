(() => {
  const get = id => document.getElementById(id);
  let openedVehicleQueries = false;
  let traces = [], selected = null, taskOptions = '', tasks = [];
  let displayPaused = false, latestSnapshot = null, latestWorkflow = null, jobs = [];
  get('trace-display-toggle').onclick=()=>{
    displayPaused=!displayPaused;
    get('trace-display-toggle').textContent=displayPaused?'繼續更新':'暫停畫面更新';
    get('trace-display-toggle').setAttribute('aria-pressed',String(displayPaused));
    get('api-traffic').classList.toggle('api-display-paused',displayPaused);
    get('trace-live-badge').textContent=displayPaused?'畫面已暫停':'即時更新中';
    get('trace-display-status').textContent=displayPaused
      ?'畫面停在 '+time(Date.now())+'。可繼續篩選、點選紀錄與閱讀 JSON；背景 API 通訊與 AGV 調度仍持續執行。'
      :'只暫停此區顯示；背景 API 通訊與 AGV 調度會繼續執行。';
    if(!displayPaused&&latestSnapshot) applySnapshot(latestSnapshot);
  };
  const roleLabel = {wcs:'WCS :8215',ecs:'ECS :8216',central:'介接服務 :8210',rcs:'RCS :8211',agv:'AGV :8212',browser:'操作畫面',test:'測試程式','CT-SIM-01':'AGV 01 :8212','CT-SIM-02':'AGV 02 :8213','CT-SIM-03':'AGV 03 :8214'};
  function sourceLabel(t) {
    if (t.source === 'api-client') return 'API 呼叫端';
    return roleLabel[t.source] || t.source || '來源未記錄';
  }
  function direction(t) { return sourceLabel(t) + ' → ' + targetLabel(t); }
  function isV1(t) { return t.path.startsWith('/api/v1/') || t.path === '/api/v1-command'; }
  function outcome(t) {
    const reply = t.response ?? {};
    if (t.status >= 400) return String(reply.message || reply.error || '請求失敗');
    if (reply._notice) return reply._notice;
    if (reply.granted === false) return '暫未核准通行' + (reply.reason ? ' · ' + reply.reason : '');
    if (reply.granted === true) return '已核准通行' + (reply.node ? ' · ' + reply.node : '');
    if (reply.ignored === true) return '收到回報，未套用更新';
    if (reply.duplicate === true || reply.code === 'DUPLICATE') return '重複請求 · 沿用既有紀錄';
    if (reply.accepted === false || reply.ok === false) return '接收方回報未接受';
    if (isRcsQuery(t)) {
      const sim = reply.simulation ?? reply;
      const bat = Number.isFinite(sim.battery_percent) ? Math.round(sim.battery_percent) : (Number.isFinite(sim.battery) ? sim.battery : null);
      if (bat !== null) {
        return ['電量 '+bat+'%', sim.current_node || sim.station, sim.phase || sim.status].filter(Boolean).join(' · ');
      }
    }
    if(t.path==='/api/heartbeat')return '心跳已驗收 · 序號 '+reply.seq;
    const record = reply.data ?? reply.task ?? reply.job ?? reply.interaction ?? reply;
    if (Array.isArray(record)) return '回傳 ' + record.length + ' 筆資料';
    if (Number.isInteger(record.total)) return '查詢共 ' + record.total + ' 筆';
    const info = [record.missionCode || record.id, record.status, record.current_node || record.station].filter(Boolean);
    if (info.length) return info.join(' · ');
    if (t.status === 202) return '已受理，等待後續處理';
    if (reply.accepted === true) return '接收方已接受';
    return reply.code || (t.method === 'GET' ? '已回傳查詢結果' : '已回應');
  }
  function v1Operation(t) {
    const path = t.path === '/api/v1-command' && typeof t.request?.path === 'string' ? t.request.path : t.path;
    const method = t.request?.method || t.method;
    if (path.endsWith('/capabilities')) return '查詢支援能力';
    if (path.includes('/robots')) return '查詢車況';
    if (path.endsWith('/resume')) return '上游放行目前步驟';
    if (path.endsWith('/cancel')) return '提出取消任務';
    if (path.endsWith('/replay')) return '重新排送事件回呼';
    if (path.includes('/missions')) return method === 'POST' ? '建立新版任務' : '查詢新版任務';
    return '新版介接請求';
  }
  function requestSummary(t) {
    const body = (t.path === '/api/v1-command' ? t.request?.body : t.request) ?? {};
    if ((t.request?.method || t.method) === 'GET') return '查詢 ' + (t.request?.path || t.path);
    const steps = Array.isArray(body.steps)
      ? body.steps.map(s => [s?.target?.code, s?.action !== 'NONE' ? s?.action : null, s?.waitFor === 'UPSTREAM' ? '等放行' : null].filter(Boolean).join('／')).filter(Boolean).join(' → ')
      : '';
    const route = body.from && body.to ? body.from + ' → ' + body.to : '';
    const details = [body.missionCode || body.task_id || body.job_id, steps || route || body.station, body.kind || body.action || body.mode || body.status,
      Number.isFinite(body.progress) ? '進度 ' + body.progress + '%' : null,
      Number.isInteger(body.stepIndex) ? '步驟 ' + body.stepIndex : null,
      Array.isArray(body.robotIds) ? (body.robotIds.length ? body.robotIds.join('、') : steps ? '自動選車' : null) : null];
    return details.filter(Boolean).join(' · ') || (t.request == null ? '無請求本文' : '查看請求欄位');
  }
  function isRcsQuery(t){return t.source==='rcs'&&t.target==='agv'&&t.method==='GET'&&(t.path==='/api/state'||t.path==='/api/sim/map'||t.path==='/api/sim/ebd');}
  const hops = {
    CREATE: {label:'下單', match:t=>(t.path==='/api/tasks'&&t.target==='rcs')
      ||(t.path==='/api/jobs'&&t.target==='wcs')
      ||(t.path==='/api/v1/missions'&&t.target==='central')
      ||t.path==='/api/maps/move'
      ||(t.path==='/api/maps/simulation'&&['transport','move'].includes(t.request?.action))},
    DISPATCH: {label:'RCS → AGV 派車', match:t=>t.source==='rcs'&&t.target==='agv'&&(t.path==='/api/missions'||t.path==='/api/sim/map'||t.path==='/api/sim/ebd')},
    REPORT: {label:'AGV → RCS 任務回報', match:t=>t.target==='rcs'&&t.path==='/api/events'
      &&(t.source==='agv'||t.source.startsWith('CT-SIM-'))},
    EQUIPMENT: {label:'WCS／RCS ↔ ECS 設備握手', match:t=>(t.target==='ecs'&&['/api/interactions','/api/map-handshake','/api/ebd-handshake','/api/equipment/sim/signals','/api/equipment/sim/batch-material'].includes(t.path))
      ||(t.target==='wcs'&&['/api/map-job-sync','/api/ebd-job-sync'].includes(t.path))}
  };
  function matchesType(type, t) {
    if (type==='ERROR') return Number(t.status)>=400;
    if (hops[type]) return t.method==='POST' && hops[type].match(t);
    if(t.path==='/api/heartbeat')return type==='HEARTBEAT'||type==='ALL';
    return type==='ALL' || (type==='V1' ? isV1(t) : type==='RCS_QUERY' ? isRcsQuery(t) : t.method===type);
  }
  function relatedJob(t) {
    return t.job_id || tasks.find(task=>task.id===t.task_id)?.job_id;
  }
  function emptyMessage(type, task, car, hop) {
    if (!hops[type]) return task!=='all' && ['GET','RCS_QUERY'].includes(type)
      ? '車況查詢通常不帶任務編號。可改選全部任務查看輪詢。'
      : '目前沒有符合篩選的傳輸紀錄。';
    const selectedJob = jobs.find(j=>j.id===task || j.task_ids?.includes(task));
    const latestJob = task==='all' && car==='all' && hop==='all'
      ? jobs.at(-1) : null;
    const job = selectedJob || latestJob;
    const parts = ['目前沒有符合篩選的「'+hops[type].label+'」紀錄。'];
    if (job && job.wait_reason) {
      parts.push('作業 '+job.id+'：'+job.wait_reason+'。');
      if (job.step==='WAIT_SOURCE' && !job.task_ids?.length) parts.push('WCS 尚未建立 RCS 子任務，這張作業還沒派車。');
    }
    if (type==='REPORT') parts.push('AGV 接單後才會主動回報進度；待命車況可用「看 RCS 查詢車況」查看。');
    if (task!=='all'||car!=='all'||hop!=='all') parts.push('可放寬任務、車輛或傳輸方向篩選。');
    parts.push('傳輸區顯示服務本次啟動後保留的紀錄。');
    return parts.join(' ');
  }
  function targetLabel(t){return t.target==='agv'?(t.vehicle_id||t.response?.vehicle_id||'AGV')+' :'+t.port:(roleLabel[t.target]||t.target);}
  function openQueries(vehicle='all',trace=null){get('trace-task').value='all';get('trace-direction').value='all';get('trace-type').value='RCS_QUERY';get('trace-vehicle').value=vehicle;selected=trace?.id||traces.find(t=>isRcsQuery(t)&&(vehicle==='all'||traceCar(t)===vehicle))?.id||null;draw();}
  function pollingCards(){
    get('rcs-query-cards').replaceChildren();
    ['CT-SIM-01','CT-SIM-02','CT-SIM-03'].forEach((id,i)=>{
      const trace=traces.find(t=>isRcsQuery(t)&&traceCar(t)===id&&(t.path==='/api/sim/map'||t.path==='/api/sim/ebd'))
        ||traces.find(t=>isRcsQuery(t)&&traceCar(t)===id);
      const card=document.createElement('button');card.type='button';card.className='rcs-query-card';card.dataset.vehicle=id;card.setAttribute('aria-pressed',String(trace?.id===selected));card.disabled=!trace;
      const title=document.createElement('strong');title.textContent='RCS → '+id;const endpoint=document.createElement('code');endpoint.textContent='GET :'+(8212+i)+(trace?.path||'/api/state');card.append(title,endpoint);
      const r=trace?.response?.simulation||trace?.response||{};
      const phase=r.phase||r.status||'已回應';
      const bat=Number.isFinite(r.battery_percent)?Math.round(r.battery_percent):(r.battery??'—');
      const node=r.current_node||r.station||'路段中';
      const info=document.createElement('span');info.textContent=trace?'HTTP '+trace.status+' · '+phase:'等待第一筆接收端紀錄';const stamp=document.createElement('small');stamp.textContent=trace?'最近收到查詢：'+time(trace.received_at??trace.at):'尚無紀錄；請確認服務連線。';card.append(info,stamp);
      if(trace){const meta=document.createElement('small');meta.textContent='位置 '+node+' · 電量 '+bat+'% · 點選看 JSON';card.append(meta);card.onclick=()=>{openQueries(id,trace);get('trace-detail').scrollIntoView({block:'nearest'});};}get('rcs-query-cards').append(card);
    });
  }
  get('show-rcs-queries').onclick=()=>openQueries();
  function traceCar(t){return t.vehicle_id||tasks.find(task=>task.id===t.task_id)?.assigned_vehicle||null;}
  function time(ms) {
    if (ms === null || ms === undefined) return '—';
    return new Date(Number(ms) + 8*3600000).toISOString().replace('T',' ').replace('Z',' +08:00');
  }
  function explanation(t) {
    if (isV1(t)) return t.path === '/api/v1-command'
      ? '介接服務將已驗證的客戶請求轉交 WCS。此次操作為「' + v1Operation(t) + '」。'
      : '外部介接入口收到「' + v1Operation(t) + '」。受理請求與車輛執行完成是不同狀態。';
    if (t.path.startsWith('/api/v1-review/')) return '操作員提交人工確認，WCS 保存後核對原車、設備及保留資源。';
    if(t.path.startsWith('/api/jobs/')&&t.path.endsWith('/cancel'))return '提出取消整張作業；HTTP 202 只代表已保存要求。WCS 會協調 RCS／ECS，最終可能為已取消、待人工確認或交接已完成。';
    if(t.path.startsWith('/api/jobs/')&&t.path.endsWith('/recover'))return '內部操作員提出人工確認與模擬復歸；202 表示已保存，WCS 核對 ECS／RCS 後才解除保留，原搬運流程不恢復。';
    if(t.path==='/api/job-recover')return 'WCS 請 RCS 核對停止、最新車況、目標占用與作業保留；直接設定模擬位置後保存收據並解除資源，同一確認不重做。';
    if(t.path==='/api/interactions/reconcile-job')return 'WCS 請 ECS 停止未完成模擬交接並保存人工對帳；保留原本已完成或待確認結果，不改寫取放料紀錄。';
    if(t.path==='/api/policy')return '內部操作員讀取或設定本服務的設備等待期限；只套用新作業／交接，不修改進行中的期限。';
    if(t.path.startsWith('/api/jobs/')&&t.path.endsWith('/continue'))return '內部操作員確認異常後繼續原作業；202 僅表示確認已保存，WCS 會核對原車與設備後接續，不設定位置或清空貨物。';
    if(t.path==='/api/job-continue-check')return 'WCS 請 RCS 核對原車、位置、停止狀態與資源保留；只查驗，不移車、不解除鎖車。';
    if(t.path==='/api/interactions/confirm-result')return 'WCS 請 ECS 保存人工確認交接實際已完成的證據；原逾時／不確定狀態保留，接續不重做本次交接。';
    if(t.path==='/api/attention')return 'WCS 彙整待人工確認與核對中的作業，查證 RCS 原作業資源；離線顯示無法確認，提醒不解除保留。';
    if(t.path==='/api/attention/policy')return '操作員設定工作台黃／紅提醒門檻，立即套用目前清單；不更改作業狀態或釋放資源。';
    if(t.path==='/api/job-cancel')return 'WCS 請 RCS 停止這張作業新增任務、派車與路徑許可；不會直接解除用車或道路預約。';
    if(t.path==='/api/interactions/cancel-job')return 'WCS 請 ECS 停止未完成的模擬交接並阻止新增動作；已完成／待確認結果不回寫為取消。';
    if (t.path==='/api/maps/move') return t.target==='central'?'外部介接入口接收場域搬運／移動請求並轉交 RCS（單號前綴 EXT-）。':'RCS 依場域地圖有向路徑與安全包絡處理外部下單（單號前綴 EXT-）。';
    if (t.path==='/api/maps/simulation') return t.method==='GET'?'讀取場域地圖多車模擬狀態。':'RCS 操作台派發場域搬運／移動／模擬控制指令（單號前綴 RCS-）。';
    if (t.path==='/api/sim/map'||t.path==='/api/sim/ebd') return t.method==='GET'?'RCS 查詢模擬車於場域地圖的即時座標、電量與載貨狀態。':'RCS 下發場域路徑與控制指令給模擬車執行。';
    if (t.path==='/api/map-handshake'||t.path==='/api/ebd-handshake') return 'RCS 與 ECS 執行雙邊防雙料取放料握手（驗證來源有料／目標無料／車輛載貨並翻轉物料信號）。';
    if (t.path==='/api/map-job-sync'||t.path==='/api/ebd-job-sync') return 'RCS 同步場域搬運作業生命週期至 WCS 追蹤清單。';
    if (t.path==='/api/logs') return '查詢每日輪替 JSONL 歷史日誌（RCS 事件或 ECS 機台信號）。';
    if (t.path==='/api/equipment/sim/batch-material') return 'ECS 批次設定目前啟用地圖全部機台為有料或無料。';
    if (t.path==='/api/jobs')return t.target==='central'?'介接服務接收整張作業需求並交給 WCS；不是直接派車。':'WCS 建立或查詢整張作業，協調 RCS 與 ECS。';
    if(t.path.startsWith('/api/job-'))return 'WCS 請 RCS 鎖定／解除整張作業使用的車輛；確保取料及送貨使用同一台車。';
    if(t.path==='/api/interactions')return 'WCS 請 ECS 執行模擬取料／放料握手，以 command_id 去重；回應包含允許與完成狀態。';
    if(t.path==='/api/equipment/sim/signals')return '操作員切換模擬機台信號，非實際 PLC 點位寫入。';
    if(t.path==='/api/tasks'&&t.request?.kind==='MOVE') return t.target==='central'?'介接服務接收點到點移動需求，轉交 RCS 建單；不執行取料或放料。':'RCS 建立 MOVE 點到點移動任務，回傳任務編號；後續再派發給可用 AGV。';
    if(isRcsQuery(t)) return 'RCS 主動查詢 '+(t.vehicle_id||t.response?.vehicle_id||'AGV')+' 的位置、電量與任務狀態。';
    if(t.path==='/api/heartbeat')return 'AGV 定期上報車況。RCS 核對啟動識別、版本及序號後，更新最後心跳時間。';
    if(t.path==='/api/roads/recover') return '操作員手動設定模擬車到等待點並解除待確認的道路預約；不是行駛任務或真車控制。';
    if(t.path==='/api/entry') return t.response?.granted?'RCS 確認點位可用並保存預留，允許此車前進。':'車端申請進站；點位占用、預留或任務條件不符時，保持原位等待。';
    if(t.path==='/api/sim/blocking-demo') return '設定三台模擬車的位置，並建立指定 AGV01 執行的 A → B 測試任務。';
    if(t.path==='/api/sim/park'||t.path==='/api/sim/position') return '手動設定模擬位置，不是讓位行駛任務。RCS 會檢查車輛及目標點是否可用。';
    if(t.path==='/api/tasks') return t.target==='central'?'操作畫面把搬運需求交給介接服務，介接服務再轉送 RCS。':'介接服務請 RCS 建立搬運任務；RCS 回傳正式任務編號。';
    if(t.path==='/api/missions'&&t.request?.kind==='MOVE') return 'RCS 派發點到點移動：先前往起點，再沿核准路徑移至終點，不執行取料或放料。';
    if(t.path==='/api/missions') return t.request?.kind==='YIELD'?'RCS 自動派出讓位任務：車端實際移到等待點，parent_task 關聯原任務。':'RCS 把搬運任務與取放料站交給 AGV 執行。';
    if(t.path==='/api/events') return 'AGV 向 RCS 回報任務狀態、進度與目前階段。';
    if(t.path.startsWith('/api/cancel/')) return '取消指定任務；執行中的任務需交由車端處理。';
    if(t.path==='/api/dispatch') return '操作人員切換 RCS 是否繼續派發排隊任務。';
    if(t.path==='/api/control') return '操作人員暫停或恢復模擬 AGV。';
    return t.method === 'GET' ? '向接收端查詢資料。' : '向接收端提交請求。';
  }
  function describe(t) {
    if (isV1(t)) return [
      t.method === 'GET' ? 'GET 查詢透過網址指定，沒有 JSON 本文。' :
      t.path === '/api/v1-command' ? 'method／path 是原始操作；client 是客戶識別；body 是轉交參數。' : 'missionCode 是外部任務編號；steps 是目的點與動作；robotIds 可指定候選車。',
      'code 是 API 結果；data.status 是任務狀態；requestId 可用來追查該次回應。'
    ];
    if(t.path==='/api/entry'&&tasks.find(task=>task.id===t.task_id)?.kind==='MOVE') return ['MOVE 點到點任務：pickup＝先前往移動起點；destination＝移動到終點；均不取放料。','granted＝通行許可；path＝核准路徑；route_token＝路徑預約。HTTP 200 仍可能需要等待。'];
    if(t.path==='/api/entry') return ['task_id＝執行任務；vehicle_id＝申請車號；stage＝pickup 取料站、destination 目的地或 move 讓位移動。','granted＝是否允許前進；path＝核准路徑；route_token＝路徑預約編號；node＝目標點；reason／blockers＝等待原因。HTTP 200 仍可能 granted:false。'];
    if(t.path==='/api/tasks') return ['request_id＝下單去重編號；kind＝TRANSPORT 搬運或 MOVE 點到點移動；from／to＝起終點。MOVE 不執行取放料。','task.id＝RCS 任務單號；timing＝任務時間點（Unix 毫秒）；duplicate＝是否重送。'];
    if(t.path==='/api/missions') return ['task_id＝RCS 任務編號；vehicle_id＝指定車號；kind＝TRANSPORT 搬運、MOVE 點到點移動或 YIELD 讓位；parent_task＝原任務；from／to＝起終點。','accepted＝車端是否接受；duplicate＝是否已收過此任務。'];
    if(t.path==='/api/events') return ['vehicle_id＝回報車號；seq＝順序；status＝狀態；progress＝百分比；phase＝目前步驟。','ok＝RCS 是否接收；ignored＝重複、舊順序或任務已結束而略過。'];
    if(t.method==='GET') return ['GET 沒有 JSON 本文，查詢目標由網址決定。','這是該次查詢的實際回應快照，不是目前即時值。'];
    return ['接收服務記錄的請求參數。','接收服務產生的回應；error 代表失敗原因。'];
  }
  function addClock(parent,label,value) {
    const item=document.createElement('div'); item.className='api-clock';
    const l=document.createElement('span'); l.textContent=label;
    const v=document.createElement('time'); v.textContent=time(value);
    if(value!==null&&value!==undefined) v.dateTime=new Date(value).toISOString();
    item.append(l,v); parent.append(item);
  }
  function milestone() {
    const requested=get('trace-task').value;
    const current=traces.find(t=>t.id===selected);
    const task=tasks.find(t=>t.id===(requested==='all'?current?.task_id:requested));
    const job = jobs.find(j=>j.id===(requested==='all' && current ? relatedJob(current) : requested))
      || (requested==='all' && !current ? jobs.at(-1) : null);
    get('task-times').replaceChildren();
    if(!task) {
      get('task-times-title').textContent = job ? 'WCS 作業 '+job.id+' ｜ '+(job.wait_reason || job.status)
        : '任務時間點：請選擇有 RCS 任務編號的紀錄';
      return;
    }
    get('task-times-title').textContent='任務時間點：'+task.id+' ｜ '+(task.assigned_vehicle||'尚未指派／舊版未記錄');
    const t=task.timing||{};
    addClock(get('task-times'),'RCS 建立任務',task.created_at);
    addClock(get('task-times'),'RCS 開始派發',t.dispatched_at);
    addClock(get('task-times'),'RCS 確認車端已接單',t.accepted_at);
    addClock(get('task-times'),'RCS 收到首次進度',t.first_progress_at);
    const end=t.completed_at||t.canceled_at||t.interrupted_at;
    addClock(get('task-times'),t.completed_at?'RCS 收到完成':t.canceled_at?'RCS 記錄取消':t.interrupted_at?'RCS 標記待確認':'任務結束',end);
    addClock(get('task-times'),'RCS 最近更新',task.updated_at);
  }
  function show(t) {
    if(!t) return;
    get('trace-empty').hidden=true;get('trace-detail').hidden=false;
    get('trace-explain').textContent=explanation(t);
    const sender = sourceLabel(t), receiver = targetLabel(t);
    get('trace-request-hop').textContent = sender + ' → ' + receiver;
    get('trace-response-hop').textContent = receiver + ' → ' + sender;
    get('trace-request-summary').textContent = requestSummary(t);
    get('trace-response-summary').textContent = 'HTTP ' + t.status + ' · ' + outcome(t)
      + (t.write_error ? ' · 回應寫入失敗' : '');
    get('trace-meta').textContent=`${t.method} ${JSON.parse('__WORKBENCH_PEERS__')[t.port]||'本機服務 '+t.port}${t.path}\n接收端處理 ${Number(t.duration_ms).toFixed(2)} ms${t.write_error?' · 回應傳送失敗：'+t.write_error:''}`;
    get('trace-times').replaceChildren();
    addClock(get('trace-times'),'① 完整收到請求',t.received_at??t.at);
    addClock(get('trace-times'),'② 回應內容已產生',t.response_ready_at);
    addClock(get('trace-times'),'③ 回應已寫入連線',t.responded_at);
    const desc=describe(t);get('request-desc').textContent=desc[0];get('response-desc').textContent=desc[1];
    get('trace-request').textContent=t.request==null?'（沒有 JSON 本文）':JSON.stringify(t.request,null,2);
    get('trace-response').textContent=t.response==null?'（沒有回應本文）':JSON.stringify(t.response,null,2);
    get('trace-identity').textContent=`作業：${t.job_id||'不適用'} ｜ 指令：${t.command_id||'不適用'} ｜ 任務：${t.task_id||'此筆沒有任務編號'} ｜ 關聯車輛：${traceCar(t)||'尚未指派／不適用'} ｜ 紀錄 ID：${t.id}`;
  }
  function draw() {
    pollingCards();
    const savedScroll=get('trace-list').scrollTop;
    const task=get('trace-task').value,type=get('trace-type').value,car=get('trace-vehicle').value;
    get('api-traffic').classList.toggle('query-view',type==='RCS_QUERY');
    const hop=get('trace-direction').value;
    const q=(get('trace-search')?.value||'').trim().toLowerCase();
    document.querySelectorAll('[data-hop]').forEach(button=>button.setAttribute('aria-pressed',String(button.dataset.hop===type)));
    const visible=traces.filter(t=>matchesType(type,t)
      &&(hop==='all'||direction(t)===hop)&&(task==='all'||t.task_id===task||relatedJob(t)===task)&&(car==='all'||traceCar(t)===car)
      &&(!q||[t.method,t.path,t.status,t.task_id,t.job_id,traceCar(t),outcome(t),requestSummary(t),t.response?.error].join(' ').toLowerCase().includes(q)));
    get('trace-count').textContent=`符合 ${visible.length} 筆，顯示 ${Math.min(60,visible.length)} 筆`;
    get('trace-list').replaceChildren();
    if(!visible.length) {
      selected=null;
      const message = emptyMessage(type,task,car,hop);
      const empty=document.createElement('div');empty.className='empty';empty.textContent=hops[type]?'此類紀錄為 0 筆':message;
      get('trace-empty').textContent=message;
      get('trace-list').append(empty);get('trace-empty').hidden=false;get('trace-detail').hidden=true;milestone();return;
    }
    if(!visible.some(t=>t.id===selected)) selected=(visible.find(t=>t.path==='/api/tasks'&&t.target==='rcs')||visible[0]).id;
    const prevSeen=draw._seen||new Set();
    const nextSeen=new Set();
    const isInitial=prevSeen.size===0;
    visible.slice(0,60).forEach(t=>{
      nextSeen.add(t.id);
      const b=document.createElement('button');b.type='button';b.className='api-entry';b.setAttribute('aria-pressed',String(t.id===selected));
      const title=document.createElement('strong');title.textContent=direction(t);
      const path=document.createElement('small');path.textContent=t.method+' '+t.path+(isV1(t)?' · '+v1Operation(t):'');
      const summary=document.createElement('small');summary.className='trace-row-summary';summary.textContent=outcome(t);
      const info=document.createElement('div');info.className='trace-time';
      const stamp=document.createElement('time');stamp.textContent=time(t.received_at??t.at);stamp.dateTime=new Date(t.received_at??t.at).toISOString();
      const status=document.createElement('span');status.textContent='HTTP '+t.status;if(Number(t.status)>=400)status.style.cssText='color:#b91c1c;font-weight:700';
      info.append(stamp,status);b.append(title,path,summary,info);b.onclick=()=>{selected=t.id;draw();};get('trace-list').append(b);
      if(!isInitial&&!prevSeen.has(t.id)&&window.UiMotion)window.UiMotion.animateEnter(b,{y:-5,duration:0.2});
    });
    draw._seen=nextSeen;
    show(visible.find(t=>t.id===selected));milestone();get('trace-list').scrollTop=savedScroll;
  }
  function applySnapshot(snapshot){
    jobs=latestWorkflow?.jobs||[];
    traces=[...new Map([...(snapshot.traffic||[]),...(latestWorkflow?.traffic||[])].map(t=>[t.id,t])).values()].sort((a,b)=>b.at-a.at);tasks=snapshot.rcs?.tasks||[];
    const directionFilter = get('trace-direction');
    const previousDirection = directionFilter.value;
    const directions = [...new Set(traces.map(direction))].sort();
    directionFilter.replaceChildren(new Option('所有傳輸方向','all'), ...directions.map(hop=>new Option(hop,hop)));
    if (previousDirection !== 'all' && previousDirection) {
      if (!directions.includes(previousDirection)) directionFilter.add(new Option(previousDirection,previousDirection));
      directionFilter.value = previousDirection;
    }
    const ids=[...new Set([...jobs].reverse().map(j=>j.id).concat([...tasks].reverse().map(t=>t.id),traces.map(t=>t.task_id).filter(Boolean)))];
    const fingerprint=ids.join('|');
    if(taskOptions!==fingerprint) {
      const previous=get('trace-task').value;get('trace-task').replaceChildren();
      const all=document.createElement('option');all.value='all';all.textContent='全部任務';get('trace-task').append(all);
      ids.forEach(id=>{const o=document.createElement('option');o.value=id;o.textContent=id;get('trace-task').append(o);});
      get('trace-task').value=ids.includes(previous)?previous:'all';taskOptions=fingerprint;
    }
    if (location.hash==='#rcs-queries' && !openedVehicleQueries) {
      openedVehicleQueries=true;
      const vehicle=new URLSearchParams(location.search).get('vehicle');
      openQueries(['CT-SIM-01','CT-SIM-02','CT-SIM-03'].includes(vehicle)?vehicle:'all');
    } else {
      draw();
    }
  }
  document.addEventListener('workflow-snapshot',event=>{latestWorkflow=event.detail;if(!displayPaused&&latestSnapshot)applySnapshot(latestSnapshot);});
  document.addEventListener('rcs-snapshot',event=>{
    latestSnapshot=event.detail;
    if(!displayPaused) applySnapshot(latestSnapshot);
  });
  document.querySelectorAll('[data-hop]').forEach(b=>b.onclick=()=>{
    get('trace-direction').value='all';
    get('trace-type').value=b.dataset.hop;
    selected=null;
    draw();
  });
  get('trace-task').onchange=()=>{selected=null;draw();};get('trace-type').onchange=()=>{selected=null;draw();};get('trace-vehicle').onchange=()=>{selected=null;draw();};
  get('trace-direction').onchange=()=>{selected=null;draw();};
  if(get('trace-search'))get('trace-search').oninput=()=>{selected=null;draw();};
  const copyJson=(preId,btn)=>{
    const text=get(preId)?.textContent||'';
    if(!text||!navigator.clipboard)return;
    navigator.clipboard.writeText(text).then(()=>{const orig=btn.textContent;btn.textContent='已複製 ✓';setTimeout(()=>{btn.textContent=orig;},1200);}).catch(()=>{});
  };
  if(get('copy-trace-req'))get('copy-trace-req').onclick=e=>copyJson('trace-request',e.currentTarget);
  if(get('copy-trace-res'))get('copy-trace-res').onclick=e=>copyJson('trace-response',e.currentTarget);
})();
