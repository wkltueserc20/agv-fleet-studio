"""V1 operator review across seven processes; all data is isolated and disposable."""
import copy
import json
import socket
import time
import uuid
import v1 as h

h.DATA=h.ROOT/'run/tests'/f'v1-review-{time.time_ns()}'
for port in range(8210,8217):
    with socket.socket() as s:s.bind(('127.0.0.1',port))
h.DATA.mkdir(parents=True)
(h.DATA/'api-clients.json').write_text(json.dumps({'clients':[{'clientId':'test','apiKey':h.KEY,'callbackUrl':None,'callbackSecret':h.SECRET}]}),encoding='utf-8')

def state():return h.call(8211,'/api/state')
def equipment():return h.call(8216,'/api/equipment')
def car(port=8212):return h.call(port,'/api/state')
def signals(station,**changes):
    device=next(d for d in equipment()['devices'] if d['id']==station)
    h.call(8216,'/api/equipment/sim/signals',dict(device,**changes))
def ops(code):return [o for o in equipment()['interactions'] if o['job_id']==h.mission(code)['internalJobId']]
def managed(code):return next(m for m in h.call(8215,'/api/v1-dashboard')['missions'] if m['missionCode']==code)
def confirmation(code,decision='CONTINUE',**extra):
    m=managed(code)
    return dict(requestId=str(uuid.uuid4()),operator='測試操作員',note='隔離測試：已核對現場狀態',decision=decision,
        stepIndex=m['currentStep'],phase=m['phase'],expectedUpdatedAt=m['updatedAt'],vehicleStopped=True,cargoConfirmed=True,
        equipmentReady=True,roadsClear=True,loaded=False,interactionCompleted=False,targetNode='I1' if decision=='CLOSE' else None,
        simulationPosition=decision=='CLOSE',**extra)
def review(code,c,expected=202,port=8215,source=None):
    return h.call(port,'/api/v1-review/'+h.mission(code)['internalJobId'],c,expected,source=source)
def restart_wcs():h.stop(8215);h.start('wcs',8215)
def done(code):return managed(code)['reviewHistory'][-1]['state']=='DONE'
def locks(code):return [l for l in state()['job_locks'] if l['job_id']==h.mission(code)['internalJobId']]
def rewrite_saved(code,change):
    p=h.DATA/'missions-v1.json';data=json.loads(p.read_text(encoding='utf-8'))
    m=next(m for m in data['missions'] if m['plan']['missionCode']==code);change(m)
    p.write_text(json.dumps(data,ensure_ascii=False),encoding='utf-8')

try:
    h.start('rcs',8211)
    for i in range(1,4):h.start('agv',8211+i,f'CT-SIM-0{i}')
    h.start('ecs',8216);h.start('wcs',8215);h.start('central',8210)
    # A normal wait is not an abnormal review, and upstream routes cannot forward
    # an operator confirmation even with an otherwise valid API key.
    start_node=car()['current_node']
    h.api('missions',h.plan('REVIEW-WAIT',[h.step(start_node,wait_for='UPSTREAM')]))
    h.wait(lambda:h.mission('REVIEW-WAIT')['status']=='WAITING')
    c=confirmation('REVIEW-WAIT')
    review('REVIEW-WAIT',c,409)
    review('REVIEW-WAIT',c,404,8210)
    review('REVIEW-WAIT',c,403,source='central')
    h.api('missions/REVIEW-WAIT/review',c,expected=422)
    restart_wcs()
    m=managed('REVIEW-WAIT');assert m['status']=='ATTENTION_REQUIRED'
    original_since=m['attentionSince']
    attention=h.call(8215,'/api/attention')
    item=next(i for i in attention['items'] if i.get('kind')=='v1')
    assert item['mission_code']=='REVIEW-WAIT' and item['resources']['known'] and len(item['resources']['vehicle_locks'])==1
    c=confirmation('REVIEW-WAIT')
    review('REVIEW-WAIT',dict(c,cargoConfirmed=False),400)
    review('REVIEW-WAIT',dict(c,expectedUpdatedAt='stale'),409)
    review('REVIEW-WAIT',c)
    h.wait(lambda:done('REVIEW-WAIT'))
    assert h.mission('REVIEW-WAIT')['status']=='WAITING' and locks('REVIEW-WAIT')
    assert not managed('REVIEW-WAIT')['attentionSince']
    review('REVIEW-WAIT',c,200)
    review('REVIEW-WAIT',dict(c,note='different'),409)
    assert len(managed('REVIEW-WAIT')['reviewHistory'])==1
    assert not any(i['job_id']==m['internalJobId'] for i in h.call(8215,'/api/attention')['items'])
    h.api('missions/REVIEW-WAIT/resume',{'stepIndex':0})
    h.wait(lambda:h.mission('REVIEW-WAIT')['status']=='COMPLETED')
    print('PASS upstream boundary; stale/incomplete confirmation rejected; restart wait reviewed without bypassing upstream; durable dedup; unified attention queue',flush=True)

    # Real ECS timeout remains immutable. Operator confirmation records separate
    # evidence and advances to upstream waiting; it never retries the timed-out pick.
    h.call(8216,'/api/policy',{'allow_wait_ms':1000,'completion_wait_ms':1000})
    signals('A',material_ready=True,auto_complete=False)
    h.api('missions',h.plan('REVIEW-ACTION',[h.step('A','LIFT','UPSTREAM'),h.step('B','DROP')],robot='CT-SIM-02'))
    h.wait(lambda:h.mission('REVIEW-ACTION')['status']=='ATTENTION_REQUIRED',120)
    assert ops('REVIEW-ACTION')[0]['status']=='TIMED_OUT'
    c=confirmation('REVIEW-ACTION');c.update(loaded=True,interactionCompleted=True)
    review('REVIEW-ACTION',c)
    h.wait(lambda:done('REVIEW-ACTION'))
    assert h.mission('REVIEW-ACTION')['status']=='WAITING' and h.mission('REVIEW-ACTION')['loaded']
    assert len(ops('REVIEW-ACTION'))==1 and ops('REVIEW-ACTION')[0]['status']=='TIMED_OUT'
    assert len([r for r in equipment()['confirmed_results'] if r['job_id']==h.mission('REVIEW-ACTION')['internalJobId']])==1
    review('REVIEW-ACTION',c,200)
    # Another restart must recognize the persisted manual equipment receipt.
    restart_wcs();c2=confirmation('REVIEW-ACTION');c2['loaded']=True
    review('REVIEW-ACTION',c2);h.wait(lambda:done('REVIEW-ACTION'))
    assert h.mission('REVIEW-ACTION')['status']=='WAITING'
    h.call(8216,'/api/policy',{'allow_wait_ms':30000,'completion_wait_ms':60000})
    h.api('missions/REVIEW-ACTION/resume',{'stepIndex':0})
    h.wait(lambda:h.mission('REVIEW-ACTION')['status']=='COMPLETED',120)
    assert len(ops('REVIEW-ACTION'))==2 and not h.mission('REVIEW-ACTION')['loaded']
    print('PASS uncertain equipment confirmed separately, never replayed; confirmed cargo persists across restart; original flow completes',flush=True)

    # Loaded cancellation is retained. Offline checks time out without releasing
    # ownership; the exact same confirmation can later finish simulated recovery.
    signals('A',material_ready=True,auto_complete=True)
    h.api('missions',h.plan('REVIEW-CLOSE',[h.step('A','LIFT','UPSTREAM'),h.step('C','DROP')],robot='CT-SIM-03'))
    h.wait(lambda:h.mission('REVIEW-CLOSE')['status']=='WAITING',120)
    h.api('missions/REVIEW-CLOSE/cancel',{'mode':'SAFE','reason':'test loaded review'})
    h.wait(lambda:h.mission('REVIEW-CLOSE')['status']=='ATTENTION_REQUIRED')
    review('REVIEW-CLOSE',confirmation('REVIEW-CLOSE'),409)
    c=confirmation('REVIEW-CLOSE','CLOSE')
    review('REVIEW-CLOSE',dict(c,loaded=True),400)
    review('REVIEW-CLOSE',dict(c,simulationPosition=False),400)
    h.stop(8214)
    review('REVIEW-CLOSE',c)
    h.wait(lambda:managed('REVIEW-CLOSE')['reviewHistory'][-1]['state']=='VERIFYING')
    assert locks('REVIEW-CLOSE')
    since=managed('REVIEW-CLOSE')['attentionSince']
    h.stop(8215)
    rewrite_saved('REVIEW-CLOSE',lambda m:m['reviews'][-1].update(deadline_at=0))
    h.start('wcs',8215)
    h.wait(lambda:h.mission('REVIEW-CLOSE')['status']=='ATTENTION_REQUIRED')
    assert managed('REVIEW-CLOSE')['reviewHistory'][-1]['state']=='BLOCKED'
    assert managed('REVIEW-CLOSE')['attentionSince']==since and locks('REVIEW-CLOSE')
    h.start('agv',8214,'CT-SIM-03')
    review('REVIEW-CLOSE',c)
    h.wait(lambda:h.mission('REVIEW-CLOSE')['status']=='CANCELLED')
    assert car(8214)['current_node']=='I1' and not locks('REVIEW-CLOSE')
    assert ops('REVIEW-CLOSE')[0]['status']=='COMPLETED'
    assert managed('REVIEW-CLOSE')['reviewHistory'][-1]['state']=='DONE'
    print('PASS loaded closure requires explicit simulation confirmation; offline timeout retains resources and first attention time; same request retries safely',flush=True)

    # Replay a stale WCS acknowledgement while the same vehicle has new work.
    # The RCS recovery receipt must be checked before any stop/reposition request.
    h.stop(8215)
    original_phase=c['phase']
    def stale(m):
        m.update(status='REVIEWING',stage=original_phase,loaded=True,finished=None)
        m['reviews'][-1].update(state='VERIFYING',resolved_at=None,deadline_at=0)
    rewrite_saved('REVIEW-CLOSE',stale)
    task=h.call(8210,'/api/tasks',{'request_id':'after-v1-recovery','kind':'MOVE','from':'I1','to':'CUT','requested_vehicle':'CT-SIM-03'},201)['task']['id']
    h.wait(lambda:car(8214)['active'] is not None)
    h.start('wcs',8215)
    h.wait(lambda:h.mission('REVIEW-CLOSE')['status']=='CANCELLED',10)
    h.wait(lambda:next(t for t in state()['tasks'] if t['id']==task)['status']=='COMPLETED',120)
    assert car(8214)['current_node']=='CUT'
    review('REVIEW-CLOSE',c,200)
    assert len([r for r in state()['job_recoveries'] if r['job_id']==h.mission('REVIEW-CLOSE')['internalJobId']])==1
    print('PASS durable receipts recover lost ACK without stopping or repositioning another task; original interactions unchanged',flush=True)

    # Reject an unpersisted confirmation before touching equipment or reservations.
    h.api('missions',h.plan('REVIEW-STORAGE',[h.step('CUT',wait_for='UPSTREAM')],robot='CT-SIM-03'))
    h.wait(lambda:h.mission('REVIEW-STORAGE')['status']=='WAITING')
    restart_wcs();c=confirmation('REVIEW-STORAGE','CLOSE');storage_id=managed('REVIEW-STORAGE')['internalJobId']
    temp=h.DATA/'missions-v1.tmp';temp.mkdir()
    review('REVIEW-STORAGE',c,503)
    assert not managed('REVIEW-STORAGE')['reviewHistory'] and any(l['job_id']==storage_id for l in state()['job_locks'])
    assert not any(r['job_id']==storage_id for r in state()['job_cancellations'])
    h.api('missions/REVIEW-STORAGE',expected=500)
    temp.rmdir();restart_wcs()
    assert h.mission('REVIEW-STORAGE')['status']=='ATTENTION_REQUIRED'
    print('PASS disk write failure accepts no operator action and releases no resources; test data:',h.DATA,flush=True)
finally:
    for p in h.PROCESSES.values():
        p.terminate()
    for p in h.PROCESSES.values():
        p.wait(10)
    for log in h.HANDLES:log.close()
