"""Targeted queue priority, client scope and internal validation checks."""
import json
import socket
import time
import v1 as h

h.DATA = h.ROOT / 'run/tests' / f'v1-priority-{time.time_ns()}'
for port in range(8210, 8217):
    with socket.socket() as s:
        s.bind(('127.0.0.1', port))
h.DATA.mkdir(parents=True)
(h.DATA / 'api-clients.json').write_text(json.dumps({'clients': [
    {'clientId': 'test', 'apiKey': h.KEY, 'callbackUrl': None, 'callbackSecret': h.SECRET},
    {'clientId': 'other', 'apiKey': h.OTHER_KEY, 'callbackUrl': None, 'callbackSecret': h.SECRET}
]}), encoding='utf-8')
try:
    h.start('rcs', 8211)
    for i in range(1, 4):
        h.start('agv', 8211+i, f'CT-SIM-0{i}')
    h.start('ecs', 8216)
    h.start('wcs', 8215)
    h.start('central', 8210)
    h.call(8215, '/api/v1-command', {'client': 'test', 'method': 'POST',
           'path': '/api/v1/missions', 'body': {}, 'query': '', 'key': None}, 400, source='central')
    spec = h.call(8210, '/api/v1-openapi.json')
    assert spec['openapi'] == '3.1.0' and len(spec['paths']) == 8
    h.api('missions', h.plan('HOLD', [h.step('A', wait_for='UPSTREAM')]))
    h.wait(lambda: h.mission('HOLD')['status'] == 'WAITING')
    h.api('missions', h.plan('LOW', [h.step('A', wait_for='UPSTREAM')], priority=10))
    h.api('missions', h.plan('HIGH', [h.step('A', wait_for='UPSTREAM')], priority=90))
    time.sleep(1)
    assert h.mission('HIGH')['status'] == h.mission('LOW')['status'] == 'CREATED'
    h.api('missions/HOLD/cancel', {'mode': 'SAFE', 'reason': 'release queue'})
    h.wait(lambda: h.mission('HIGH')['status'] == 'WAITING')
    assert h.mission('LOW')['status'] == 'CREATED'
    h.api('missions/HIGH/resume', {'stepIndex': 0})
    h.wait(lambda: h.mission('HIGH')['status'] == 'COMPLETED')
    h.wait(lambda: h.mission('LOW')['status'] == 'WAITING')
    h.api('missions/LOW/cancel', {'mode': 'SAFE', 'reason': 'done'})
    h.wait(lambda: h.mission('LOW')['status'] == 'CANCELLED')
    # Same upstream number can belong to another client without taking ownership
    # of the first client's internal job, events, or idempotency receipt.
    other = h.api('missions', h.plan('HOLD', [h.step('P3', wait_for='UPSTREAM')], robot='CT-SIM-03'), key=h.OTHER_KEY)
    assert other['data']['internalJobId'] != h.mission('HOLD')['internalJobId']
    h.wait(lambda: h.api('missions/HOLD', key=h.OTHER_KEY)['data']['status'] == 'WAITING')
    assert h.mission('HOLD')['status'] == 'CANCELLED'
    assert h.api('robots/CT-SIM-03')['data']['missionCode'] is None
    h.api('missions/HOLD/cancel', {'mode': 'FORCE', 'reason': 'other client done'}, key=h.OTHER_KEY)
    h.wait(lambda: h.api('missions/HOLD', key=h.OTHER_KEY)['data']['status'] == 'CANCELLED')
    dashboard = h.call(8210, '/api/v1-dashboard')
    assert all(d['status'] == 'UNCONFIGURED' and d['attempts'] == 0 for d in dashboard['deliveries'])
    print('PASS priority ordering without preemption; client-scoped missionCode; no cross-client robot mission leak; unconfigured callbacks retained; OpenAPI; internal malformed command', flush=True)
finally:
    for p in h.PROCESSES.values():
        p.terminate()
    for p in h.PROCESSES.values():
        p.wait(10)
    for log in h.HANDLES:
        log.close()
