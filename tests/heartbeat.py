"""Check live AGV reports and RCS expiry while GET polling still works."""
import http.server
import json
import os
import threading
import time

import v1 as lab


class ControlledVehicle(http.server.BaseHTTPRequestHandler):
    vehicle_id = "CT-SIM-02"
    state = {
        "vehicle_id": vehicle_id, "online": True, "boot_id": "controlled-boot",
        "telemetry_version": 1, "current_node": "P2", "x": 48, "y": 64,
        "paused": False, "battery": 85, "pending_callbacks": 0, "progress": 0,
    }

    def reply(self, body):
        raw = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_GET(self):
        self.reply(dict(self.state, sample_at=time.time_ns() // 1_000_000))

    def do_POST(self):
        assert self.path == "/api/missions", self.path
        mission = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.state["active"] = mission
        self.reply({"accepted": True, "vehicle_id": self.vehicle_id, "task_id": mission["task_id"]})

    def log_message(self, *args):
        pass


def reading(number):
    return next(v for v in lab.call(8211, "/api/snapshot")["vehicles"] if v["vehicle_id"] == f"CT-SIM-0{number}")


def report(seq, expected=200, source=ControlledVehicle.vehicle_id, **changes):
    state = ControlledVehicle.state
    body = dict(vehicle_id=state["vehicle_id"], boot_id=state["boot_id"], version=1,
                seq=seq, sample_at=time.time_ns() // 1_000_000, battery=85,
                x=state["x"], y=state["y"], current_node=state["current_node"],
                paused=False, task_id=None, faulted=False)
    return lab.call(8211, "/api/heartbeat", dict(body, **changes), expected, source=source)


def main():
    os.environ["RCS_HEARTBEAT_TIMEOUT_MS"] = "2500"
    lab.DATA = lab.ROOT / "run/tests" / f"heartbeat-{time.time_ns()}"
    lab.DATA.mkdir(parents=True)
    with http.server.ThreadingHTTPServer(("127.0.0.1", 8213), ControlledVehicle) as fake:
        threading.Thread(target=fake.serve_forever, daemon=True).start()
        try:
            lab.start("rcs", 8211)
            lab.start("agv", 8212, "CT-SIM-01")
            lab.start("agv", 8214, "CT-SIM-03")
            lab.wait(lambda: reading(1).get("heartbeat_status") == "FRESH", 12)
            seq = reading(1)["heartbeat_seq"]
            lab.call(8212, "/api/control", {"paused": True})
            lab.wait(lambda: reading(1)["heartbeat_seq"] > seq and reading(1)["paused"], 12)
            assert reading(1)["heartbeat_timeout_ms"] == 2500
            lab.wait(lambda: any(t["path"] == "/api/heartbeat" and t["request"].get("paused")
                                 for t in lab.call(8211, "/api/traces")["traces"]), 12)

            lab.wait(lambda: reading(2).get("heartbeat_status") == "WAITING", 12)
            assert report(1, 403, source="CT-SIM-03")["error"]
            assert report(1, 409, boot_id="old-boot")["error"]
            assert report(1, 400, sample_at=1)["error"]
            assert report(1)["seq"] == 1 and reading(2)["dispatch_eligible"]
            timestamp = reading(2)["heartbeat_at"]
            assert report(1)["ignored"]
            assert reading(2)["heartbeat_at"] == timestamp
            lab.wait(lambda: reading(2)["heartbeat_status"] == "STALE", 6)
            assert reading(2)["online"] and not reading(2)["dispatch_eligible"]

            assignment = lab.call(8211, "/api/tasks", {
                "request_id": "heartbeat-stale", "kind": "MOVE", "from": "A", "to": "B",
                "requested_vehicle": ControlledVehicle.vehicle_id,
            }, 201)["task"]["id"]
            time.sleep(.8)
            assert ControlledVehicle.state.get("active") is None
            report(2)
            lab.wait(lambda: (reading(2).get("active") or {}).get("task_id") == assignment, 8)
            entry = {"task_id": assignment, "vehicle_id": ControlledVehicle.vehicle_id, "stage": "pickup"}
            route = lab.call(8211, "/api/entry", entry)
            assert route["granted"]
            lab.wait(lambda: reading(2)["heartbeat_status"] == "STALE", 6)
            xy = next(n for n in lab.call(8211, "/api/map")["nodes"] if n["id"] == "A")
            ControlledVehicle.state.update(current_node="A", x=xy["x"], y=xy["y"],
                                           route_token=route["route_token"], progress=37)
            lab.wait(lambda: reading(2)["current_node"] == "A", 6)
            reservations = lambda: lab.call(8211, "/api/state")["roads"]["reservations"]
            assert any(r["task_id"] == assignment for r in reservations())
            assert not lab.call(8211, "/api/entry", dict(entry, stage="destination"))["granted"]
            report(3, task_id=assignment)
            lab.wait(lambda: not any(r["task_id"] == assignment for r in reservations()), 6)
            print("PASS live idle and paused heartbeat, boot and sequence checks, timeout, dispatch and road retention", flush=True)
        finally:
            for port in list(lab.PROCESSES):
                lab.stop(port)
            for file in lab.HANDLES:
                file.close()
            fake.shutdown()


if __name__ == "__main__":
    main()
