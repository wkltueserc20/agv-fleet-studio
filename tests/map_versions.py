import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
from tempfile import mkdtemp
from time import monotonic, sleep
from urllib.error import HTTPError
from urllib.request import Request, urlopen
import uuid

ROOT = Path(__file__).resolve().parent.parent


def find_binary() -> Path:
    candidates = [
        ROOT / "target" / "launcher" / "debug" / "rust-rcs-lab.exe",
        ROOT / "target" / "debug" / "rust-rcs-lab.exe",
    ]
    existing = [p for p in candidates if p.exists()]
    if not existing:
        raise FileNotFoundError("rust-rcs-lab.exe not built; run build.ps1 first")
    return max(existing, key=lambda p: p.stat().st_mtime)


def reserve_ports(count: int) -> list[int]:
    sockets = []
    try:
        for _ in range(count):
            sk = socket.socket()
            sk.bind(("127.0.0.1", 0))
            sockets.append(sk)
        return [sk.getsockname()[1] for sk in sockets]
    finally:
        for sk in sockets:
            sk.close()


def main() -> None:
    binary = find_binary()
    work_dir = Path(mkdtemp(prefix="test-map-versions-", dir=ROOT / "run" / "tests")).resolve()
    actual_ports = reserve_ports(7)
    ports = {8210 + i: actual_ports[i] for i in range(7)}
    config = work_dir / "deployment.json"
    config.write_text(
        json.dumps(
            {
                "services": {
                    str(logical): {
                        "listen": f"127.0.0.1:{actual}",
                        "connect": f"127.0.0.1:{actual}",
                    }
                    for logical, actual in ports.items()
                }
            }
        ),
        encoding="utf-8",
    )
    env = {
        **os.environ,
        "RCS_DEPLOYMENT_FILE": str(config),
        "RCS_DATA_DIR": str(work_dir),
    }

    children = {}
    streams = []

    def api(path: str, body=None, expected: int = 200, service: int = 8211):
        req = Request(
            f"http://127.0.0.1:{ports[service]}{path}",
            json.dumps(body).encode("utf-8") if body is not None else None,
            {"Content-Type": "application/json"},
        )
        try:
            resp = urlopen(req, timeout=6)
        except HTTPError as err:
            resp = err
        with resp:
            data = json.load(resp)
            assert resp.status == expected, (path, resp.status, expected, data)
            return data

    def start(port: int, role: str, *args: str):
        stream = (work_dir / f"{port}.log").open("ab")
        streams.append(stream)
        children[port] = subprocess.Popen(
            [str(binary), "--role", role, *args],
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=stream,
            stderr=subprocess.STDOUT,
            creationflags=subprocess.CREATE_NO_WINDOW,
        )

    def wait(check, seconds: float = 25.0):
        deadline = monotonic() + seconds
        while monotonic() < deadline:
            try:
                value = check()
                if value:
                    return value
            except Exception:
                pass
            sleep(0.25)
        raise AssertionError(f"Timed out waiting for condition (logs in {work_dir})")

    try:
        for port, role in [(8211, "rcs"), (8210, "central"), (8215, "wcs"), (8216, "ecs")]:
            start(port, role)
        for idx in range(1, 4):
            start(8211 + idx, "agv", "--vehicle-id", f"CT-SIM-0{idx}")

        wait(lambda: all(api("/health", service=p).get("ok") for p in ports))
        assert api("/api/map")["version_id"] == 0

        # 1. Save a new EBD map version with equipment boxes
        graph = {
            "nodes": {
                "1": [0.0, 0.0],
                "2": [1000.0, 0.0],
                "3": [2000.0, 0.0],
                "4": [1000.0, 1000.0],
                "5": [2000.0, 1000.0],
            },
            "directions": [
                ["1", "2"],
                ["2", "1"],
                ["2", "3"],
                ["3", "2"],
                ["2", "4"],
                ["4", "2"],
                ["4", "5"],
                ["5", "4"],
                ["3", "5"],
                ["5", "3"],
            ],
            "headings": {"1": 1.7, "4": -89.1},
            "edge_headings": {"1->2": 0.0, "4->5": 0.0},
        }
        equipment = [
            {"code": "PS1", "name": "Power", "x": -1200.0, "y": -500.0, "w": 800.0, "h": 1000.0},
            {"code": "EQ_B", "name": "Cell B", "x": 2400.0, "y": -500.0, "w": 1600.0, "h": 1200.0},
        ]
        saved = api(
            "/api/maps/versions",
            {"source": "ebd", "name": "Standalone Test EBD", "graph": graph, "equipment": equipment},
            expected=201,
        )
        vid = saved["id"]

        # 2. Save station mappings (pure production definitions including a pass-through waypoint)
        rev = 0
        for tag, mapping in [
            (
                "1",
                {
                    "purpose": "transfer",
                    "code": "PS1",
                    "label": "Station 1",
                    "initial_vehicle": None,
                    "model_id": "EQP-006",
                    "equipment_side": "front",
                },
            ),
            (
                "2",
                {
                    "purpose": "waypoint",
                    "code": "",
                    "label": "Main Corridor",
                    "initial_vehicle": None,
                },
            ),
            (
                "3",
                {
                    "purpose": "transfer",
                    "code": "EQ_B",
                    "label": "Station 3",
                    "initial_vehicle": None,
                    "model_id": "EQP-004",
                    "equipment_side": "front",
                },
            ),
            (
                "4",
                {
                    "purpose": "charging",
                    "code": "CHG_4",
                    "label": "Charger 4",
                    "initial_vehicle": None,
                    "model_id": "EQP-006",
                    "equipment_side": "right",
                },
            ),
            (
                "5",
                {
                    "purpose": "transfer",
                    "code": "EQ_C",
                    "label": "Station 5",
                    "initial_vehicle": None,
                },
            ),
        ]:
            reply = api(
                "/api/maps/stations",
                {"version": vid, "action": "save", "expected_revision": rev, "tag": tag, "mapping": mapping},
            )
            rev = reply["stations"]["revision"]

        # Configure simulation-only AGV starting positions via /api/maps/sim-spawns
        spawns_reply = api(
            "/api/maps/sim-spawns",
            {"version": vid, "spawns": {"CT-SIM-01": "1", "CT-SIM-02": "4", "CT-SIM-03": None}},
        )
        assert spawns_reply["sim_spawns"] == {"CT-SIM-01": "1", "CT-SIM-02": "4"}
        rev = spawns_reply["stations"]["revision"]

        stations_reply = api(f"/api/maps/stations?id={vid}")
        assert len(stations_reply["equipment"]) == 2
        assert stations_reply["sim_spawns"] == {"CT-SIM-01": "1", "CT-SIM-02": "4"}

        # 3. Pause dispatch and activate EBD version
        api("/api/dispatch", {"enabled": False})
        wait(lambda: api("/api/maps/versions")["operation_blocker"] is None)
        assert api("/api/maps/activate", {"version": vid, "expected_active": 0})["active"] == vid

        # Verify both RCS (8211) and external integration (8210) serve equipment & custom fields
        for svc in (8211, 8210):
            m = api("/api/map", service=svc)
            assert m["version_id"] == vid and m["units"] == "mm"
            assert len(m["equipment"]) == 2
            tag4 = next(n for n in m["nodes"] if n["id"] == "4")
            assert tag4["model_id"] == "EQP-006" and tag4["equipment_side"] == "right"
            assert tag4["heading_deg"] == -89.1 and m["edge_headings"]["1->2"] == 0.0

        # 4. Verify editing active version is allowed while paused & vehicles stopped
        reply = api(
            "/api/maps/stations",
            {
                "version": vid,
                "action": "save",
                "expected_revision": rev,
                "tag": "5",
                "mapping": {
                    "purpose": "transfer",
                    "code": "EQ_C",
                    "label": "Station 5 Updated",
                    "initial_vehicle": None,
                    "model_id": "EQP-004",
                    "equipment_side": "left",
                },
            },
        )
        rev = reply["stations"]["revision"]

        # Verify active version cannot be deleted
        api("/api/maps/versions/delete", {"id": vid}, expected=409)

        # 5. Verify both CT-SIM-01 and CT-SIM-02 are synced and online
        fleet = api("/api/vehicles", service=8210)["vehicles"]
        assert len(fleet) == 2
        assert {v["vehicle_id"]: v["current_node"] for v in fleet} == {
            "CT-SIM-01": "1",
            "CT-SIM-02": "4",
        }

        # 6. Enable dispatch; verify occupied target is rejected with 409
        api("/api/dispatch", {"enabled": True})
        api(
            "/api/maps/move",
            {
                "version": vid,
                "vehicle_id": "CT-SIM-01",
                "request_id": str(uuid.uuid4()),
                "from": "1",
                "to": "4",
            },
            expected=409,
            service=8210,
        )

        # 7. Dispatch CT-SIM-01 (1 -> 3) and CT-SIM-02 (4 -> 5) and wait for arrival
        api(
            "/api/maps/move",
            {
                "version": vid,
                "vehicle_id": "CT-SIM-01",
                "request_id": str(uuid.uuid4()),
                "from": "1",
                "to": "3",
            },
            service=8210,
        )
        wait(
            lambda: next(
                v for v in api("/api/vehicles", service=8210)["vehicles"] if v["vehicle_id"] == "CT-SIM-01"
            )["current_node"]
            == "3"
        )
        api(
            "/api/maps/move",
            {
                "version": vid,
                "vehicle_id": "CT-SIM-02",
                "request_id": str(uuid.uuid4()),
                "from": "4",
                "to": "5",
            },
            service=8210,
        )
        wait(
            lambda: next(
                v for v in api("/api/vehicles", service=8210)["vehicles"] if v["vehicle_id"] == "CT-SIM-02"
            )["current_node"]
            == "5"
        )

        # 7b. Verify version rename API
        renamed = api("/api/maps/versions/rename", {"id": vid, "name": "EBD Renamed Loop"})
        assert renamed["name"] == "EBD Renamed Loop"
        assert api("/api/map", service=8211)["version_name"] == "EBD Renamed Loop"

        # 7c. Verify RCS auto-selects nearest vehicle when vehicle_id is omitted + EBD cancel + Fault/Recover
        tr = api(
            "/api/maps/simulation",
            {
                "version": vid,
                "revision": rev,
                "vehicle_id": None,
                "action": "transport",
                "request_id": str(uuid.uuid4()),
                "from": "3",
                "to": "1",
            },
        )
        assert tr.get("task_id", "").startswith("EBD-")
        assert tr["simulation"]["vehicle_id"] == "CT-SIM-01"
        canceled = api(f"/api/cancel/{tr['task_id']}", {})
        assert canceled["ok"] is True
        snap = api("/api/snapshot", service=8211)
        tr_task = next(t for t in snap["rcs"]["tasks"] if t["id"] == tr["task_id"])
        assert tr_task["status"] == "CANCELED"

        # Fault blocks new move until recovered
        api(
            "/api/maps/simulation",
            {
                "version": vid,
                "revision": rev,
                "vehicle_id": "CT-SIM-01",
                "action": "fault",
                "reason": "Test drive fault",
                "request_id": str(uuid.uuid4()),
            },
        )
        api(
            "/api/maps/simulation",
            {
                "version": vid,
                "revision": rev,
                "vehicle_id": "CT-SIM-01",
                "action": "move",
                "target": "2",
                "request_id": str(uuid.uuid4()),
            },
            expected=409,
        )
        rec = api(
            "/api/maps/simulation",
            {
                "version": vid,
                "revision": rev,
                "vehicle_id": "CT-SIM-01",
                "action": "recover",
                "request_id": str(uuid.uuid4()),
            },
        )
        assert rec["simulation"]["status"] == "READY"

        # 8. Roll back to version 0 and delete version 1
        api("/api/dispatch", {"enabled": False})
        wait(lambda: api("/api/maps/versions")["operation_blocker"] is None)
        assert api("/api/maps/activate", {"version": 0, "expected_active": vid})["active"] == 0
        assert api("/api/maps/versions/delete", {"id": vid})["deleted"] == vid
        api("/api/maps/versions/delete", {"id": 0}, expected=409)
        print("OK: tests/map_versions.py passed all checks.")
    finally:
        for proc in children.values():
            if proc.poll() is None:
                proc.terminate()
        for proc in children.values():
            try:
                proc.wait(8)
            except Exception:
                proc.kill()
        for stream in streams:
            stream.close()
        shutil.rmtree(work_dir, ignore_errors=True)


if __name__ == "__main__":
    main()
