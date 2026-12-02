"""An upstream cancellation supersedes a pending operator continuation."""
import json
import socket
import time
import uuid
import v1 as h

h.DATA=h.ROOT/'run/tests'/f'v1-review-cancel-{time.time_ns()}'
for port in range(8210,8217):
    with socket.socket() as s:s.bind(('127.0.0.1',port))
h.DATA.mkdir(parents=True)
(h.DATA/'api-clients.json').write_text(json.dumps({'clients':[{'clientId':'test','apiKey':h.KEY,'callbackUrl':None,'callbackSecret':h.SECRET}]}),encoding='utf-8')
try:
    h.start('rcs',8211)
    for i in range(1,4):h.start('agv',8211+i,f'CT-SIM-0{i}')
    h.start('ecs',8216);h.start('wcs',8215);h.start('central',8210)
    node=h.call(8212,'/api/state')['current_node']
    h.api('missions',h.plan('CANCEL-REVIEW',[h.step(node,wait_for='UPSTREAM')]))
    h.wait(lambda:h.mission('CANCEL-REVIEW')['status']=='WAITING')
    h.stop(8215);h.start('wcs',8215)
    m=h.mission('CANCEL-REVIEW');h.stop(8212)
    c={'requestId':str(uuid.uuid4()),'operator':'Race Test','note':'isolated cancellation priority check','decision':'CONTINUE',
       'stepIndex':m['currentStep'],'phase':m['phase'],'expectedUpdatedAt':m['updatedAt'],'vehicleStopped':True,
       'cargoConfirmed':True,'equipmentReady':True,'roadsClear':True,'loaded':False}
    h.call(8215,'/api/v1-review/'+m['internalJobId'],c,202)
    h.wait(lambda:h.mission('CANCEL-REVIEW')['status']=='REVIEWING')
    h.api('missions/CANCEL-REVIEW/cancel',{'mode':'FORCE','reason':'cancel wins'})
    h.wait(lambda:h.mission('CANCEL-REVIEW')['status']=='CANCELLING')
    managed=lambda:next(x for x in h.call(8215,'/api/v1-dashboard')['missions'] if x['internalJobId']==m['internalJobId'])
    assert managed()['reviewHistory'][-1]['state']=='SUPERSEDED_BY_CANCEL'
    h.api('missions/CANCEL-REVIEW/resume',{'stepIndex':0},expected=409)
    h.start('agv',8212,'CT-SIM-01')
    h.wait(lambda:h.mission('CANCEL-REVIEW')['status']=='CANCELLED')
    assert not h.call(8211,'/api/state')['tasks']
    assert not any(d['payload']['eventType']=='MISSION_REVIEW_COMPLETED' for d in h.call(8215,'/api/v1-dashboard')['deliveries'])
    print('PASS upstream cancel supersedes pending manual continuation; no normal movement or review-completed event is published',flush=True)
finally:
    for p in h.PROCESSES.values():p.terminate()
    for p in h.PROCESSES.values():p.wait(10)
    for f in h.HANDLES:f.close()
