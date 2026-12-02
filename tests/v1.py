"""External v1 contract through all seven real processes, using isolated data."""
import hashlib
import hmac
import http.server
import json
import os
from pathlib import Path
import socket
import subprocess
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / 'run/tests' / f'v1-{time.time_ns()}'
PROCESSES = {}
HANDLES = []
received = []
KEY = str(uuid.uuid4()) + str(uuid.uuid4())
OTHER_KEY = str(uuid.uuid4()) + str(uuid.uuid4())
SECRET = str(uuid.uuid4()) + str(uuid.uuid4())

class Sink(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        raw = self.rfile.read(int(self.headers['Content-Length']))
        assert hmac.compare_digest(self.headers['X-Signature'], hmac.new(SECRET.encode(), raw, hashlib.sha256).hexdigest())
        event = json.loads(raw)
        received.append((event, raw))
        # Exercise lost/error acknowledgement; every event must keep the same ID/body.
        self.send_response(503 if sum(e['eventId'] == event['eventId'] for e, _ in received) == 1 else 204)
        self.end_headers()
    def log_message(self, *_):
        pass

def call(port, path, body=None, expected=200, key=None, idem=None, source=None):
    headers = {'Content-Type': 'application/json'}
    if key is not None:
        headers['Authorization'] = 'Bearer ' + key
    if idem is not None:
        headers['Idempotency-Key'] = idem
    if source:
        headers['X-Lab-Source'] = source
    request = urllib.request.Request(f'http://127.0.0.1:{port}{path}',
        data=None if body is None else json.dumps(body).encode(), headers=headers)
    try:
        with urllib.request.urlopen(request, timeout=15) as r:
            status, result = r.status, json.load(r)
    except urllib.error.HTTPError as e:
        status, result = e.code, json.load(e)
    assert status == expected, (port, path, status, result)
    return result

def api(path, body=None, expected=200, idem=None, key=KEY):
    return call(8210, '/api/v1/' + path, body, expected, key,
                idem or (str(uuid.uuid4()) if body is not None else None))

def start(role, port, vehicle=None):
    log = (DATA / f'{port}.log').open('a', encoding='utf-8')
    HANDLES.append(log)
    args = [str(ROOT / 'target/debug/rust-rcs-lab.exe'), '--role', role]
    if vehicle:
        args += ['--vehicle-id', vehicle]
    PROCESSES[port] = subprocess.Popen(args, cwd=ROOT,
        env=dict(os.environ, RCS_DATA_DIR=str(DATA)), stdout=log, stderr=log,
        creationflags=subprocess.CREATE_NO_WINDOW)
    wait(lambda: healthy(port), 12)

def healthy(port):
    try:
        return call(port, '/health')['ok']
    except OSError:
        return False

def stop(port):
    p = PROCESSES.pop(port)
    p.terminate()
    p.wait(10)

def wait(predicate, seconds=100):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.15)
    raise AssertionError('Timed out: ' + str(DATA))

def mission(code):
    return api('missions/' + code)['data']

def step(code, action='NONE', wait_for='NONE', kind='NODE'):
    return {'target': {'type': kind, 'code': code}, 'action': action, 'waitFor': wait_for}

def plan(code, steps, robot='CT-SIM-01', **extra):
    return dict(missionCode=code, robotIds=[robot], steps=steps, **extra)

def main():
    for port in range(8210, 8217):
        with socket.socket() as s:
            s.bind(('127.0.0.1', port))
    DATA.mkdir(parents=True)
    sink = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Sink)
    threading.Thread(target=sink.serve_forever, daemon=True).start()
    config = {'clients': [
        {'clientId': 'test', 'apiKey': KEY, 'callbackUrl': f'http://127.0.0.1:{sink.server_port}/events', 'callbackSecret': SECRET},
        {'clientId': 'other', 'apiKey': OTHER_KEY, 'callbackUrl': None, 'callbackSecret': SECRET}]}
    (DATA / 'api-clients.json').write_text(json.dumps(config), encoding='utf-8')
    try:
        start('rcs', 8211)
        for i in range(1, 4):
            start('agv', 8211 + i, f'CT-SIM-0{i}')
        start('ecs', 8216)
        start('wcs', 8215)
        start('central', 8210)
        assert call(8210, '/api/v1/capabilities', expected=401)['code'] == 'UNAUTHORIZED'
        api('robots', expected=401, key='wrong')
        caps = api('capabilities')['data']
        assert caps['extensions'] == [] and caps['coordinateUnit'] == 'SCHEMATIC'
        assert len(api('robots')['data']) == 3
        assert api('robots/CT-SIM-02')['data']['robotId'] == 'CT-SIM-02'
        api('robots/missing', expected=404)
        api('robots/CT-SIM-01/charge', {}, expected=422)
        call(8215, '/api/v1-command', {}, expected=403)
        p = plan('MOVE-1', [step('A', wait_for='UPSTREAM'), step('P1')])
        call(8210, '/api/v1/missions', p, expected=400, key=KEY)
        idem = str(uuid.uuid4())
        original = api('missions', p, idem=idem)
        assert original['data']['status'] == 'CREATED'
        assert api('missions', p, idem=idem) == original
        assert api('missions', p)['code'] == 'DUPLICATE'
        api('missions', dict(p, priority=80), expected=409)
        api('missions', dict(p, missionCode='DIFFERENT'), idem=idem, expected=409)
        api('missions/MOVE-1', key=OTHER_KEY, expected=404)
        assert api('missions', key=OTHER_KEY)['data']['total'] == 0
        api('missions', dict(p, missionCode='BAD', groupId='not-implemented'), expected=400)
        api('missions', plan('BAD-ACTION', [step('A', action='ROLLER_IN')]), expected=422)
        api('missions', plan('CARGO-ONLY', [step('A', action='LIFT')]), expected=422)
        api('missions', plan('BAD-AREA', [step('UNKNOWN', kind='AREA')]), expected=400)
        api('missions/MOVE-1/resume', {'stepIndex': 0}, expected=409)
        wait(lambda: mission('MOVE-1')['status'] == 'WAITING')
        assert mission('MOVE-1')['phase'] == 'UPSTREAM'
        time.sleep(.8)
        assert mission('MOVE-1')['currentStep'] == 0
        api('missions/MOVE-1/resume', {'stepIndex': 1}, expected=409)
        resume_key = str(uuid.uuid4())
        released = api('missions/MOVE-1/resume', {'stepIndex': 0}, idem=resume_key)
        assert api('missions/MOVE-1/resume', {'stepIndex': 0}, idem=resume_key) == released
        wait(lambda: mission('MOVE-1')['status'] == 'COMPLETED')
        assert not any(l['job_id'] == mission('MOVE-1')['internalJobId'] for l in call(8211, '/api/state')['job_locks'])
        assert api('missions?status=COMPLETED&robotId=CT-SIM-01&from=2020-01-01T00%3A00%3A00Z&limit=1')['data']['total'] == 1
        api('missions?from=bad', expected=400)
        api('missions?limit=0', expected=400)
        print('PASS auth, validation, identity isolation, exact replay, upstream wait/resume, RCS resource release', flush=True)

        # A real multi-step cargo flow uses ECS, holding cargo through an upstream wait.
        api('missions', plan('CARGO-1', [step('A', 'LIFT'), step('P1', wait_for='UPSTREAM'), step('B', 'DROP')], robot='CT-SIM-02'))
        wait(lambda: mission('CARGO-1')['status'] == 'WAITING', 140)
        assert mission('CARGO-1')['loaded']
        api('missions/CARGO-1/resume', {'stepIndex': 1})
        wait(lambda: mission('CARGO-1')['status'] == 'COMPLETED', 120)
        assert not mission('CARGO-1')['loaded']
        ops = [o for o in call(8216, '/api/equipment')['interactions'] if o['job_id'] == mission('CARGO-1')['internalJobId']]
        assert len(ops) == 2 and all(o['status'] == 'COMPLETED' for o in ops)
        print('PASS multi-step transport, ECS actions, cargo retained while upstream waits', flush=True)

        # SAFE must drain the current move, instead of using the FORCE stop path.
        api('missions', plan('SAFE-1', [step('C'), step('P2')], robot='CT-SIM-03'))
        wait(lambda: any(t['job_id'] == mission('SAFE-1')['internalJobId'] and t['status'] == 'RUNNING' for t in call(8211, '/api/state')['tasks']))
        api('missions/SAFE-1/cancel', {'mode': 'SAFE', 'reason': 'test current-action drain'})
        wait(lambda: mission('SAFE-1')['status'] == 'CANCELLED', 120)
        tasks = [t for t in call(8211, '/api/state')['tasks'] if t['job_id'] == mission('SAFE-1')['internalJobId']]
        assert len(tasks) == 1 and tasks[0]['status'] == 'COMPLETED'
        api('missions/SAFE-1/cancel', {'mode': 'SAFE', 'reason': 'too late'}, expected=409)
        print('PASS SAFE cancellation finishes current move and prevents next step', flush=True)

        # AREA target, then FORCE while stationary at a normal upstream wait.
        api('missions', plan('AREA-1', [step('IDLE', wait_for='UPSTREAM', kind='AREA')], robot='CT-SIM-01'))
        wait(lambda: mission('AREA-1')['status'] == 'WAITING', 120)
        assert mission('AREA-1')['resolvedNode'] in ('I1', 'I2')
        api('missions/AREA-1/cancel', {'mode': 'FORCE', 'reason': 'stationary force'})
        wait(lambda: mission('AREA-1')['status'] == 'CANCELLED')
        print('PASS AREA resolution and FORCE cancellation on verified stationary robot', flush=True)

        wait(lambda: all(d['status'] == 'DELIVERED' for d in call(8210, '/api/v1-dashboard')['deliveries']), 60)
        events = call(8210, '/api/v1-dashboard')['deliveries']
        assert all(d['attempts'] == 2 for d in events)
        assert {'MISSION_STARTED', 'MISSION_STEP_ARRIVED', 'MISSION_WAITING', 'MISSION_COMPLETED', 'MISSION_CANCELLED'} <= {d['payload']['eventType'] for d in events}
        for d in events:
            matching = [raw for e, raw in received if e['eventId'] == d['payload']['eventId']]
            assert len(matching) == 2 and matching[0] == matching[1]
        saved = mission('MOVE-1')
        stop(8215)
        # Seed a persisted dead letter (without waiting 156s) to test administrative
        # replay after restart. Network retry timing above uses the real 1s delay.
        persisted = json.loads((DATA / 'missions-v1.json').read_text(encoding='utf-8'))
        persisted['deliveries'][0]['status'] = 'DEAD_LETTER'
        event_id = persisted['deliveries'][0]['payload']['eventId']
        (DATA / 'missions-v1.json').write_text(json.dumps(persisted), encoding='utf-8')
        start('wcs', 8215)
        assert mission('MOVE-1') == saved
        assert api('missions', p, idem=idem) == original
        api(f'events/{event_id}/replay', {}, key=OTHER_KEY, expected=404)
        api(f'events/{event_id}/replay', {})
        wait(lambda: call(8210, '/api/v1-dashboard')['deliveries'][0]['status'] == 'DELIVERED')
        assert len({raw for event, raw in received if event['eventId'] == event_id}) == 1
        print('PASS signed durable callbacks, stable eventId/body, 503 retry, restart persistence', flush=True)
        # Recoverable work must not silently restart using reset simulator telemetry.
        api('missions', plan('RESTART-WAIT', [step('B', wait_for='UPSTREAM')], robot='CT-SIM-02'))
        wait(lambda: mission('RESTART-WAIT')['status'] == 'WAITING')
        stop(8215)
        start('wcs', 8215)
        assert mission('RESTART-WAIT')['status'] == 'ATTENTION_REQUIRED'
        assert any(l['job_id'] == mission('RESTART-WAIT')['internalJobId'] for l in call(8211, '/api/state')['job_locks'])
        api('missions/RESTART-WAIT/resume', {'stepIndex': 0}, expected=409)
        print('PASS restart retains active reservation and blocks ordinary upstream resume', flush=True)
        # No API key or callback secret may enter trace payloads.
        for port in (8210, 8215):
            traces = json.dumps(call(port, '/api/traces'))
            assert KEY not in traces and OTHER_KEY not in traces and SECRET not in traces
        print('PASS no secrets in traffic logs; test data:', DATA, flush=True)
    finally:
        for p in PROCESSES.values():
            p.terminate()
        for p in PROCESSES.values():
            p.wait(10)
        for h in HANDLES:
            h.close()
        sink.shutdown()


if __name__ == "__main__":
    main()
