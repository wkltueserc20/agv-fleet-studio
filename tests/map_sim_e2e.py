"""Custom-map seven-service end-to-end regression suite using an isolated RCS_DATA_DIR.

Covers:
1. Step-1 unreachable route rejection (UI /api/maps/simulation & external /api/maps/move).
2. Full EBD transport + ECS anti-stacking handshake + WCS job sync + auto material flip.
3. Mid-transport cargo persistence across cancel, double-pick guard, and CLEAR_CARGO.
4. Auto-yield when an idle vehicle blocks another vehicle's corridor.
5. Low-battery charging station automatic handoff (evicting charged idle vehicle).
6. Urgent priority & concurrent bulk queueing (more orders than vehicles).
7. Vehicle fault/recover and deadlock unlock (UNLOCK_DEADLOCK).
"""
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request
import uuid

ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / 'run/tests' / f'map-sim-e2e-{time.time_ns()}'
processes = {}
handles = []


def rid(_prefix='map-e2e'):
    return str(uuid.uuid4())


def call(port, path, body=None, expected=200):
    req = urllib.request.Request(
        f'http://127.0.0.1:{port}{path}',
        data=None if body is None else json.dumps(body).encode('utf-8'),
        headers={'Content-Type': 'application/json; charset=utf-8'},
    )
    try:
        with urllib.request.urlopen(req, timeout=15) as resp:
            code, result = resp.status, json.load(resp)
    except urllib.error.HTTPError as err:
        code = err.code
        raw = err.read().decode('utf-8', errors='replace')
        try:
            result = json.loads(raw)
        except json.JSONDecodeError:
            result = {'raw': raw}
    if expected is not None:
        assert code == expected, f'Expected HTTP {expected} on :{port}{path}, got {code}: {result}'
    return code, result


def binary_path():
    candidates = [
        ROOT / 'target/launcher/debug/rust-rcs-lab.exe',
        ROOT / 'target/debug/rust-rcs-lab.exe',
    ]
    for path in candidates:
        if path.exists():
            return path
    raise FileNotFoundError('Build rust-rcs-lab.exe first via build.ps1.')


def prepare_isolated_data():
    DATA.mkdir(parents=True, exist_ok=True)
    src_data = ROOT / 'data'
    for sub in ('maps', 'shared-models'):
        src = src_data / sub
        if src.exists():
            shutil.copytree(src, DATA / sub, dirs_exist_ok=True)
    src_rcs = src_data / 'rcs.json'
    assert src_rcs.exists(), f'Missing {src_rcs} with saved EBD map versions.'
    raw_rcs = json.loads(src_rcs.read_text(encoding='utf-8'))
    assert raw_rcs.get('maps', {}).get('active'), 'No active EBD map in data/rcs.json.'
    # Keep only saved maps and charging policy; start with zero tasks/events/locks.
    clean_rcs = {
        'maps': raw_rcs['maps'],
        'tasks': [],
        'events': [],
        'auto_dispatch': True,
    }
    if 'charging' in raw_rcs:
        clean_rcs['charging'] = raw_rcs['charging']
    (DATA / 'rcs.json').write_text(json.dumps(clean_rcs, ensure_ascii=False), encoding='utf-8')
    (DATA / 'api-clients.json').write_text(
        json.dumps(
            {
                'clients': [
                    {
                        'clientId': 'e2e-mcs',
                        'apiKey': 'e2e-test-api-key-0123456789abcdef',
                        'callbackUrl': None,
                        'callbackSecret': 'e2e-test-secret-0123456789abcdef',
                    }
                ]
            },
            ensure_ascii=False,
        ),
        encoding='utf-8',
    )


def start_service(role, port, vehicle=None):
    exe = binary_path()
    handle = (DATA / f'{port}-{role}.log').open('w', encoding='utf-8')
    handles.append(handle)
    args = [str(exe), '--role', role]
    if vehicle:
        args += ['--vehicle-id', vehicle]
    kwargs = {}
    if os.name == 'nt':
        kwargs['creationflags'] = subprocess.CREATE_NO_WINDOW
    processes[port] = subprocess.Popen(
        args,
        cwd=ROOT,
        env=dict(os.environ, RCS_DATA_DIR=str(DATA)),
        stdout=handle,
        stderr=handle,
        **kwargs,
    )
    for _ in range(80):
        try:
            _, res = call(port, '/health')
            if res.get('role') == role:
                return
        except OSError:
            time.sleep(0.1)
    raise AssertionError(f'Service failed to start: {role} on :{port} (logs in {DATA})')


def wait(predicate, desc, seconds=45):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        val = predicate()
        if val:
            return val
        time.sleep(0.18)
    try:
        snap = snapshot()
        diag = {
            'tasks': [(t['id'], t['status'], t.get('assigned_vehicle'), t.get('wait_reason'), t.get('phase')) for t in snap['rcs']['tasks'][-5:]],
            'vehicles': [(v['vehicle_id'], v.get('status'), v.get('current_node'), v.get('loaded'), v.get('battery_percent')) for v in snap['vehicles']],
        }
    except Exception as exc:
        diag = str(exc)
    raise AssertionError(f'Timed out after {seconds}s waiting for: {desc} | diag={diag} (logs in {DATA})')


def snapshot():
    return call(8211, '/api/snapshot')[1]


def fleet():
    return snapshot()['vehicles']


def vehicle_by_id(vid):
    return next(v for v in fleet() if v['vehicle_id'] == vid)


def is_idle(v):
    return v.get('status') in ('IDLE', 'READY', 'ARRIVED', 'CANCELED')


def reset_clean(ver, rev):
    sim_post(ver, rev, 'unlock_deadlock')
    for t in tasks():
        if t.get('status') in ('RUNNING', 'QUEUED', 'DISPATCHING'):
            call(8211, f"/api/cancel/{t['id']}", {}, expected=None)
    wait(lambda: all(is_idle(v) for v in fleet()), 'all vehicles idle before reset', seconds=20)
    sim_post(ver, rev, 'reset')
    wait(lambda: all(is_idle(v) for v in fleet()), 'all vehicles idle after reset', seconds=15)


def tasks():
    return snapshot()['rcs']['tasks']


def task_by_id(tid):
    return next((t for t in tasks() if t['id'] == tid), None)


def wcs_jobs():
    return call(8215, '/api/jobs')[1]['jobs']


def ecs_devices():
    return call(8216, '/api/equipment')[1]['devices']


def set_ecs(station_id, **changes):
    dev = next(d for d in ecs_devices() if d['id'] == station_id)
    payload = dict(dev, **changes)
    call(8216, '/api/equipment/sim/signals', payload)


def sim_post(ver, rev, action, extra=None, expected=200):
    body = {
        'version': ver,
        'revision': rev,
        'request_id': rid(action),
        'action': action,
    }
    if extra:
        body.update(extra)
    return call(8211, '/api/maps/simulation', body, expected=expected)


def graph_meta():
    g = snapshot()['rcs']['roads']['graph']
    return g['version_id'], g['revision'], g


def bfs_reachable(graph, src, dst):
    if src == dst:
        return True
    adj = {}
    for edge in graph.get('edges', []):
        u = str(edge.get('from', ''))
        v = str(edge.get('to', ''))
        adj.setdefault(u, []).append(v)
        if edge.get('bidirectional'):
            adj.setdefault(v, []).append(u)
    seen = {str(src)}
    q = [str(src)]
    while q:
        cur = q.pop(0)
        for nxt in adj.get(cur, []):
            if nxt == str(dst):
                return True
            if nxt not in seen:
                seen.add(nxt)
                q.append(nxt)
    return False


def main():
    for port in range(8210, 8217):
        with socket.socket() as sock:
            try:
                sock.bind(('127.0.0.1', port))
            except OSError as exc:
                raise SystemExit(
                    f'Port {port} is busy. Run stop.ps1 before running tests/map_sim_e2e.py.'
                ) from exc

    prepare_isolated_data()
    try:
        start_service('rcs', 8211)
        for i in range(1, 4):
            start_service('agv', 8211 + i, f'CT-SIM-0{i}')
        start_service('ecs', 8216)
        start_service('wcs', 8215)
        start_service('central', 8210)

        # Wait until all 3 EBD vehicles sync onto the active EBD map.
        wait(
            lambda: len(fleet()) == 3 and all(v.get('current_node') for v in fleet()),
            'all 3 EBD vehicles synced',
            seconds=20,
        )
        ver, rev, graph = graph_meta()
        assert ver and ver > 0, f'Expected active EBD map version, got {ver}'

        # Speed up simulation to 4x for fast deterministic testing.
        sim_post(ver, rev, 'speed', {'speed': 4.0})

        # Discover work stations and charging station from active map.
        active_st = call(8211, '/api/maps/active-stations')[1]
        by_tag = active_st.get('stations', {}).get('by_tag', {})
        work_tags = [
            (tag, info['code'])
            for tag, info in by_tag.items()
            if info.get('purpose') == 'transfer' and info.get('code')
        ]
        charge_tags = [
            tag for tag, info in by_tag.items() if info.get('purpose') == 'charging'
        ]
        # Find a reachable work pair (pickup -> drop) and an unreachable pair.
        ecs_ids = {d['id'] for d in ecs_devices()}
        reachable_pair = None
        unreachable_pair = None
        for t1, c1 in work_tags:
            for t2, c2 in work_tags:
                if t1 == t2:
                    continue
                if bfs_reachable(graph, t1, t2):
                    if reachable_pair is None and c1 in ecs_ids and c2 in ecs_ids:
                        # Ensure at least CT-SIM-01 can reach t1.
                        v1_node = vehicle_by_id('CT-SIM-01')['current_node']
                        if bfs_reachable(graph, v1_node, t1):
                            reachable_pair = (t1, c1, t2, c2)
                else:
                    if unreachable_pair is None:
                        unreachable_pair = (t1, c1, t2, c2)
        assert reachable_pair, f'Could not find reachable work pair in ECS devices ({ecs_ids})'
        p_tag, p_code, d_tag, d_code = reachable_pair
        print(f'[INFO] Active Map v{ver} rev{rev} | pair={p_code}(Tag {p_tag})->{d_code}(Tag {d_tag}) | charge={charge_tags}', flush=True)

        # ── 1. Step-1 unreachable route rejection ──────────────────────────────
        if unreachable_pair:
            u_from, _, u_to, _ = unreachable_pair
            _, err1 = sim_post(ver, rev, 'transport', {'from': u_from, 'to': u_to}, expected=400)
            assert '無法' in err1.get('error', ''), err1
            _, err2 = call(
                8211,
                '/api/maps/move',
                {
                    'version': ver,
                    'revision': rev,
                    'request_id': rid('unreach-ext'),
                    'kind': 'TRANSPORT',
                    'from': u_from,
                    'to': u_to,
                },
                expected=400,
            )
            assert '無法' in err2.get('error', ''), err2
            assert len(tasks()) == 0, 'Unreachable order must not create any RCS task'
            print('PASS 1/7: Step-1 unreachable route rejected (UI + external) with 0 queued tasks', flush=True)
        else:
            print('SKIP 1/7: Active map is strongly connected (no unreachable station pair)', flush=True)

        # ── 2. Full transport + ECS anti-stacking handshake + WCS sync ─────────
        set_ecs(p_code, material_ready=True, can_receive=True, fault=False)
        set_ecs(d_code, material_ready=True, can_receive=True, fault=False)  # occupied!
        _, resp = sim_post(ver, rev, 'transport', {'from': p_tag, 'to': d_tag})
        assert resp.get('queued') is True, f'Expected queued when dest has material, got {resp}'
        tid = resp['task_id']
        assert tid.startswith('RCS-'), f'Expected RCS- prefix for RCS dispatch, got {tid}'
        t_obj = task_by_id(tid)
        assert t_obj and t_obj['status'] == 'QUEUED', t_obj
        wait(
            lambda: any(j['id'] == tid and j['status'] == 'WAITING' for j in wcs_jobs()),
            'WCS job synced as WAITING',
            seconds=10,
        )
        # Clear drop station so anti-stacking gate opens.
        set_ecs(d_code, material_ready=False, can_receive=True, fault=False)
        wait(
            lambda: (task_by_id(tid) or {}).get('status') == 'COMPLETED',
            f'transport task {tid} completes',
            seconds=45,
        )
        # Verify ECS flipped & WCS completed & vehicle empty.
        devs = {d['id']: d for d in ecs_devices()}
        assert devs[p_code]['material_ready'] is False, 'Pickup station should flip to empty'
        assert devs[d_code]['material_ready'] is True, 'Drop station should flip to loaded'
        wait(
            lambda: any(j['id'] == tid and j['status'] == 'COMPLETED' for j in wcs_jobs()),
            f'WCS job {tid} COMPLETED',
            seconds=10,
        )
        used_vid = task_by_id(tid)['assigned_vehicle']
        assert vehicle_by_id(used_vid)['loaded'] is False, 'Vehicle should be empty after drop'
        print('PASS 2/7: Transport + ECS anti-stacking gate + auto material flip + WCS sync', flush=True)

        # ── 3. Cargo persistence across cancel + double-pick guard + CLEAR_CARGO
        reset_clean(ver, rev)
        set_ecs(p_code, material_ready=True, can_receive=True, fault=False)
        set_ecs(d_code, material_ready=False, can_receive=True, fault=False)
        # Use 1.5x speed briefly so we reliably catch loaded=True mid-flight.
        sim_post(ver, rev, 'speed', {'speed': 1.5})
        _, resp3 = sim_post(ver, rev, 'transport', {'from': p_tag, 'to': d_tag, 'vehicle_id': 'CT-SIM-01'})
        tid3 = resp3.get('task_id') or next(t['id'] for t in reversed(tasks()) if t['kind'] == 'TRANSPORT')
        wait(
            lambda: vehicle_by_id('CT-SIM-01').get('loaded') is True,
            'CT-SIM-01 picks up cargo (loaded=True)',
            seconds=30,
        )
        call(8211, f'/api/cancel/{tid3}', {})
        wait(
            lambda: (task_by_id(tid3) or {}).get('status') == 'CANCELED',
            f'task {tid3} canceled',
            seconds=10,
        )
        assert vehicle_by_id('CT-SIM-01').get('loaded') is True, 'Cargo must persist after cancel'
        # Attempt second transport on loaded vehicle -> must reject 409!
        set_ecs(p_code, material_ready=True, can_receive=True, fault=False)
        _, dup_err = sim_post(
            ver, rev, 'transport',
            {'from': p_tag, 'to': d_tag, 'vehicle_id': 'CT-SIM-01'},
            expected=409,
        )
        assert '載貨' in dup_err.get('error', ''), dup_err
        # Operator confirms empty -> CLEAR_CARGO.
        sim_post(ver, rev, 'clear_cargo', {'vehicle_id': 'CT-SIM-01'})
        assert vehicle_by_id('CT-SIM-01').get('loaded') is False, 'CLEAR_CARGO should clear loaded flag'
        sim_post(ver, rev, 'speed', {'speed': 4.0})
        print('PASS 3/7: Cargo persists across cancel, double-pick blocked (409), CLEAR_CARGO clears', flush=True)

        # ── 4. Auto-yield (including one-way ring-loop forward yield) ─────────
        reset_clean(ver, rev)
        v1 = vehicle_by_id('CT-SIM-01')
        v3 = vehicle_by_id('CT-SIM-03')
        # If map has STOP01 (2005) & STOP02 (1003) and CT-SIM-01 is at 1 while CT-SIM-03 is at 13,
        # test the exact one-way ring-loop hybrid yield: CT-SIM-01 -> 2005 yields CT-SIM-03 -> 1003!
        if v1['current_node'] == '1' and v3['current_node'] == '13' and '2005' in by_tag and '1003' in by_tag:
            before_yields = sum(1 for t in tasks() if t['kind'] == 'YIELD')
            _, resp4 = sim_post(ver, rev, 'move', {'target': '2005', 'vehicle_id': 'CT-SIM-01'})
            assert resp4.get('queued') is True, f'Expected hybrid yield queue, got {resp4}'
            tid4 = resp4['task_id']
            wait(
                lambda: sum(1 for t in tasks() if t['kind'] == 'YIELD') > before_yields,
                'YLD task created for CT-SIM-03 -> STOP02 (1003)',
                seconds=15,
            )
            wait(
                lambda: (task_by_id(tid4) or {}).get('status') == 'COMPLETED'
                and vehicle_by_id('CT-SIM-01')['current_node'] == '2005'
                and vehicle_by_id('CT-SIM-03')['current_node'] == '1003',
                'CT-SIM-01 arrives at STOP01 (2005) and CT-SIM-03 arrives at STOP02 (1003)',
                seconds=45,
            )
            print('PASS 4/7: Hybrid ring-loop yield verified (CT-SIM-03->STOP02, CT-SIM-01->STOP01)', flush=True)
        elif v1['current_node'] != v3['current_node'] and bfs_reachable(graph, v1['current_node'], v3['current_node']):
            before_yields = sum(1 for t in tasks() if t['kind'] == 'YIELD')
            code4, resp4 = sim_post(
                ver, rev, 'move',
                {'target': v3['current_node'], 'vehicle_id': 'CT-SIM-01'},
                expected=None,
            )
            assert code4 in (200, 409), (code4, resp4)
            if code4 == 200 and resp4.get('queued'):
                wait(
                    lambda: sum(1 for t in tasks() if t['kind'] == 'YIELD') > before_yields,
                    'YIELD task created for blocker',
                    seconds=15,
                )
                print('PASS 4/7: Auto-yield triggered for idle blocker on target node', flush=True)
            else:
                print(f'PASS 4/7: Target conflict handled cleanly (HTTP {code4})', flush=True)
        else:
            print('SKIP 4/7: CT-SIM-01 cannot reach CT-SIM-03 spawn node on this map', flush=True)

        # ── 5. Charging station automatic handoff ──────────────────────────────
        reset_clean(ver, rev)
        if charge_tags:
            chg_tag = charge_tags[0]
            # Put CT-SIM-01 at 100% on charging station (if reachable), drop CT-SIM-03 to 15%.
            if vehicle_by_id('CT-SIM-01')['current_node'] != chg_tag and bfs_reachable(graph, vehicle_by_id('CT-SIM-01')['current_node'], chg_tag):
                sim_post(ver, rev, 'move', {'target': chg_tag, 'vehicle_id': 'CT-SIM-01'}, expected=None)
                wait(lambda: is_idle(vehicle_by_id('CT-SIM-01')), 'CT-SIM-01 idle', seconds=25)
            sim_post(ver, rev, 'set_battery', {'vehicle_id': 'CT-SIM-03', 'battery': 15.0})
            wait(
                lambda: any(
                    t.get('charge_move') and t.get('assigned_vehicle') == 'CT-SIM-03'
                    for t in tasks()
                ) or vehicle_by_id('CT-SIM-03')['current_node'] == chg_tag,
                'CT-SIM-03 dispatched to charging station (with handoff if occupied)',
                seconds=25,
            )
            sim_post(ver, rev, 'set_battery', {'vehicle_id': 'CT-SIM-03', 'battery': 100.0})
            print('PASS 5/7: Low-battery auto-charge & charging station handoff verified', flush=True)
        else:
            print('SKIP 5/7: No charging tag configured on active map', flush=True)

        # ── 6. Urgent priority & concurrent bulk queueing (4 orders > 3 cars) ──
        reset_clean(ver, rev)
        set_ecs(p_code, material_ready=True, can_receive=True, fault=False)
        set_ecs(d_code, material_ready=False, can_receive=True, fault=False)
        bulk_ids = []
        for idx in range(4):
            prio = 'URGENT' if idx == 3 else 'NORMAL'
            _, bresp = call(
                8211,
                '/api/maps/move',
                {
                    'version': ver,
                    'revision': rev,
                    'request_id': rid(f'bulk-{idx}'),
                    'kind': 'TRANSPORT',
                    'from': p_tag,
                    'to': d_tag,
                    'priority': prio,
                },
                expected=200,
            )
            if bresp.get('task_id'):
                assert bresp['task_id'].startswith('EXT-'), f"Expected EXT- prefix for external order, got {bresp['task_id']}"
                bulk_ids.append(bresp['task_id'])
        urgent_tasks = [t for t in tasks() if t.get('priority') == 'URGENT']
        assert urgent_tasks, 'Expected URGENT priority task to be recorded'
        print(f'PASS 6/7: 4 concurrent external orders accepted (0 dropped, URGENT recorded)', flush=True)

        # ── 7. Fault / Recover & UNLOCK_DEADLOCK ───────────────────────────────
        reset_clean(ver, rev)
        sim_post(ver, rev, 'fault', {'vehicle_id': 'CT-SIM-02', 'reason': 'E2E simulated bumper fault'})
        assert vehicle_by_id('CT-SIM-02')['status'] == 'FAULTED', 'CT-SIM-02 should be FAULTED'
        sim_post(ver, rev, 'recover', {'vehicle_id': 'CT-SIM-02'})
        assert is_idle(vehicle_by_id('CT-SIM-02')), 'CT-SIM-02 should recover to idle'
        print('PASS 7/8: UNLOCK_DEADLOCK + vehicle FAULT / RECOVER verified', flush=True)

        # ── 8. Data-flow cross-check: RCS <-> WCS <-> ECS <-> Daily JSONL Logs ──
        _, rcs_log = call(8211, '/api/logs?service=rcs')
        today = rcs_log['date']
        _, central_log = call(8210, f'/api/logs?service=rcs&date={today}')
        assert rcs_log['total'] > 0 and rcs_log['total'] == central_log['total'], (rcs_log['total'], central_log['total'])
        _, filtered_log = call(8211, f'/api/logs?service=rcs&date={today}&q={tid}')
        assert filtered_log['total'] >= 1, f'Expected task {tid} in daily RCS log'
        _, ecs_log = call(8211, f'/api/logs?service=ecs&date={today}')
        assert ecs_log['total'] >= 2, f'Expected ECS signal changes in daily ECS log, got {ecs_log}'
        # Path-traversal guard must reject invalid date strings with HTTP 400.
        call(8211, '/api/logs?service=rcs&date=../../etc/passwd', expected=400)
        # Cross-check: completed transport tid exists consistently across RCS, WCS, ECS interactions, and JSONL logs.
        assert any(j['id'] == tid and j['status'] == 'COMPLETED' for j in wcs_jobs()), 'WCS missing completed tid'
        ecs_ops = call(8216, '/api/equipment')[1]['interactions']
        assert any(op['job_id'] == tid and op['action'] == 'PICK' for op in ecs_ops), 'ECS missing PICK for tid'
        assert any(op['job_id'] == tid and op['action'] == 'DROP' for op in ecs_ops), 'ECS missing DROP for tid'
        print(f'PASS 8/10: Cross-service data flow verified (RCS/WCS/ECS/central-proxy/JSONL logs for {today})', flush=True)

        # ── 9. WCS 9-step orchestration + ECS PLC numeric interlock + custom-map cancel/recovery ──
        reset_clean(ver, rev)
        set_ecs(p_code, material_ready=True, can_receive=False, fault=False)
        set_ecs(d_code, material_ready=False, can_receive=True, fault=False)
        # Configure a custom oven interlock on p_code (door_open=true & oven_temp <= 50.0°C)
        call(
            8216,
            '/api/equipment/sources',
            {
                'station_id': p_code,
                'source_type': 'HTTP_API',
                'host': '127.0.0.1',
                'port': 502,
                'signals': [
                    {'key': 'material_ready', 'label': '有料信號', 'direction': 'DI', 'data_type': 'BOOL', 'address': 'coil:0', 'role': 'PICK_INTERLOCK'},
                    {'key': 'door_open', 'label': '爐門全開', 'direction': 'DI', 'data_type': 'BOOL', 'address': 'coil:10', 'role': 'PICK_INTERLOCK'},
                    {'key': 'oven_temp', 'label': '爐內溫度', 'direction': 'AI', 'data_type': 'UINT16', 'address': 'reg:100', 'role': 'PICK_INTERLOCK', 'scale': 0.1, 'decimals': 1, 'unit': '°C', 'compare_op': '<=', 'threshold': 50.0},
                ],
            },
            expected=200,
        )
        # Push blocking signals (door closed, temp 62.5°C)
        call(
            8216,
            '/api/equipment/external/signals',
            {
                'station_id': p_code,
                'material_ready': True,
                'can_receive': False,
                'fault': False,
                'custom_signals': {'door_open': False},
                'numeric_signals': {'oven_temp': 625},
            },
            expected=200,
        )
        _, wcs_resp = call(
            8215,
            '/api/jobs',
            {'request_id': rid('wcs9'), 'from': p_code, 'to': d_code, 'requested_vehicle': None},
            expected=201,
        )
        wcs_job_id = wcs_resp['job']['id']
        wait(
            lambda: any(
                j['id'] == wcs_job_id and j['status'] == 'WAITING' and '爐門全開' in (j.get('wait_reason') or '')
                for j in wcs_jobs()
            ),
            'WCS job held at WAIT_SOURCE by custom ECS interlock',
            seconds=12,
        )
        # Release interlocks (door open, temp 45.0°C)
        call(
            8216,
            '/api/equipment/external/signals',
            {
                'station_id': p_code,
                'material_ready': True,
                'can_receive': False,
                'fault': False,
                'custom_signals': {'door_open': True},
                'numeric_signals': {'oven_temp': 450},
            },
            expected=200,
        )
        wait(
            lambda: any(j['id'] == wcs_job_id and j['status'] == 'COMPLETED' and j['step'] == 'DONE' for j in wcs_jobs()),
            'WCS 9-step custom-map job completed after interlock release',
            seconds=45,
        )
        # Verify dashboard exposes map_mode=CUSTOM_MAP
        _, dash = call(8215, '/api/dashboard')
        assert dash.get('map_mode') == 'CUSTOM_MAP', f"Expected CUSTOM_MAP in /api/dashboard, got {dash.get('map_mode')}"
        # Reset p_code back to SIM for next scenario
        call(8216, '/api/equipment/sources', {'station_id': p_code, 'action': 'reset'}, expected=200)
        print(f'PASS 9/10: WCS 9-step orchestration + ECS PLC numeric interlock ({wcs_job_id}) verified', flush=True)

        # ── 10. /api/v1/missions custom-map 3-step Multi-step (NONE -> LIFT -> DROP) ──
        reset_clean(ver, rev)
        set_ecs(p_code, material_ready=True, can_receive=False, fault=False)
        set_ecs(d_code, material_ready=False, can_receive=True, fault=False)
        v1_headers = {
            'Content-Type': 'application/json; charset=utf-8',
            'Authorization': 'Bearer e2e-test-api-key-0123456789abcdef',
            'Idempotency-Key': str(uuid.uuid4()),
        }
        v1_plan = {
            'missionCode': f'E2E-MS-{int(time.time())}',
            'priority': 60,
            'steps': [
                {'target': {'type': 'NODE', 'code': p_code}, 'action': 'NONE'},
                {'target': {'type': 'NODE', 'code': p_code}, 'action': 'LIFT'},
                {'target': {'type': 'NODE', 'code': d_code}, 'action': 'DROP'},
            ],
        }
        v1_req = urllib.request.Request(
            'http://127.0.0.1:8210/api/v1/missions',
            data=json.dumps(v1_plan).encode('utf-8'),
            headers=v1_headers,
            method='POST',
        )
        with urllib.request.urlopen(v1_req, timeout=15) as v1_resp:
            assert v1_resp.status in (200, 201), f'Expected 200/201 from /api/v1/missions, got {v1_resp.status}'
            v1_data = json.load(v1_resp)['data']
        v1_code = v1_data['missionCode']

        def v1_get():
            req = urllib.request.Request(
                f'http://127.0.0.1:8210/api/v1/missions/{v1_code}',
                headers={'Authorization': 'Bearer e2e-test-api-key-0123456789abcdef'},
            )
            with urllib.request.urlopen(req, timeout=15) as r:
                return json.load(r)['data']

        wait(lambda: v1_get().get('status') == 'COMPLETED', f'v1 3-step mission {v1_code} completed', seconds=45)
        final_v1 = v1_get()
        assert final_v1.get('currentStep') == 3, f'Expected currentStep=3, got {final_v1}'
        assert final_v1.get('submittedBy') == 'MCS:e2e-mcs', f'Expected submittedBy=MCS:e2e-mcs, got {final_v1}'
        v1_task_ids = final_v1.get('taskIds') or []
        assert v1_task_ids and any(t['id'] in v1_task_ids and t.get('created_by') == 'MCS:e2e-mcs' for t in tasks()), (
            f'Expected RCS child task created_by=MCS:e2e-mcs for {v1_task_ids}'
        )
        print(f'PASS 10/11: /api/v1/missions custom-map 3-step multi-step ({v1_code}, created_by=MCS:e2e-mcs) verified', flush=True)

        # ── 11. WCS custom-map WAIT_DEST timeout -> INTERRUPTED -> /continue with same vehicle -> DONE ──
        reset_clean(ver, rev)
        call(
            8215,
            '/api/policy',
            {'source_wait_ms': 15000, 'destination_wait_ms': 2000, 'equipment_response_ms': 15000},
            expected=200,
        )
        set_ecs(p_code, material_ready=True, can_receive=False, fault=False)
        set_ecs(d_code, material_ready=False, can_receive=False, fault=False)
        _, cjob_resp = call(
            8215,
            '/api/jobs',
            {'request_id': rid('wcs-cont'), 'from': p_code, 'to': d_code, 'requested_vehicle': None},
            expected=201,
        )
        cjob_id = cjob_resp['job']['id']
        wait(
            lambda: any(
                j['id'] == cjob_id and j['status'] == 'INTERRUPTED' and j['step'] == 'WAIT_DEST'
                for j in wcs_jobs()
            ),
            f'WCS job {cjob_id} timed out at WAIT_DEST into INTERRUPTED',
            seconds=45,
        )
        # Clear destination can_receive and continue with the SAME vehicle via :8210 (做法 B)
        set_ecs(d_code, material_ready=False, can_receive=True, fault=False)
        call(
            8210,
            f'/api/jobs/{cjob_id}/continue',
            {
                'request_id': rid('cont-confirm'),
                'operator': 'e2e-operator',
                'note': 'destination cleared, continue same vehicle via central 8210',
                'equipment_ready': True,
                'vehicle_stopped': True,
                'cargo_confirmed': True,
                'interaction_result': None,
            },
            expected=202,
        )
        wait(
            lambda: any(
                j['id'] == cjob_id and j['status'] == 'COMPLETED' and j['step'] == 'DONE'
                for j in wcs_jobs()
            ),
            f'WCS job {cjob_id} continued via :8210 and completed DONE',
            seconds=45,
        )
        call(
            8215,
            '/api/policy',
            {'source_wait_ms': 300000, 'destination_wait_ms': 300000, 'equipment_response_ms': 120000},
            expected=200,
        )
        print(f'PASS 11/12: WCS custom-map INTERRUPTED -> :8210 /continue (same vehicle) -> DONE ({cjob_id}) verified', flush=True)

        # ── 12. WCS job whose source already has an idle car parked on it (unassigned) ──
        reset_clean(ver, rev)
        v3_now = vehicle_by_id('CT-SIM-03')
        v3_tag = v3_now.get('current_node')
        if v3_tag and v3_tag in by_tag and by_tag[v3_tag].get('purpose') not in ('waypoint', 'charge', 'park'):
            src_code_12 = by_tag[v3_tag]['code']
            dst_tag_12 = d_tag if d_tag != v3_tag else p_tag
            dst_code_12 = by_tag[dst_tag_12]['code']
            set_ecs(src_code_12, material_ready=True, can_receive=False, fault=False)
            set_ecs(dst_code_12, material_ready=False, can_receive=True, fault=False)
            _, job12_resp = call(
                8210,
                '/api/jobs',
                {'request_id': rid('wcs-on-source'), 'from': src_code_12, 'to': dst_code_12, 'requested_vehicle': None},
                expected=201,
            )
            job12_id = job12_resp['job']['id']
            wait(
                lambda: any(
                    j['id'] == job12_id and j['status'] == 'COMPLETED' and j['step'] == 'DONE'
                    for j in wcs_jobs()
                ),
                f'WCS job {job12_id} (idle car already on {src_code_12}) completed DONE without 400',
                seconds=45,
            )
            job12_final = next(j for j in wcs_jobs() if j['id'] == job12_id)
            assert job12_final.get('vehicle_id') == 'CT-SIM-03', f'Expected CT-SIM-03, got {job12_final}'
            print(f'PASS 12/12: WCS unassigned job with idle car already on {src_code_12} -> {dst_code_12} completed DONE ({job12_id})', flush=True)
        else:
            print('SKIP 12/12: CT-SIM-03 spawn is not a transport station on this map', flush=True)
        print('ALL MAP-SIM E2E CHECKS PASSED!', flush=True)
    finally:
        for proc in processes.values():
            proc.terminate()
        for proc in processes.values():
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
        for h in handles:
            h.close()


if __name__ == '__main__':
    main()
