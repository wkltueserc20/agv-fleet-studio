"""Verify RCS distinguishes an AGV rejection from a lost or mismatched reply."""
import http.server
import json
import threading
import time

import v1 as lab


class Vehicle(http.server.BaseHTTPRequestHandler):
    attempts = []
    vehicle_id = "CT-SIM-01"
    node, x, y = "P1", 30, 55

    def respond(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        self.respond(200, {
            "vehicle_id": self.vehicle_id, "online": True, "boot_id": "test-boot",
            "sample_at": time.time_ns() // 1_000_000, "current_node": self.node,
            "x": self.x, "y": self.y, "paused": False, "pending_callbacks": 0,
        })

    def do_POST(self):
        assert self.path == "/api/missions", self.path
        task = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert task["expected_boot_id"] == "test-boot"
        self.attempts.append(task["task_id"])
        if task["to"] != "C":
            self.respond(409, {
                "accepted": False, "task_id": task["task_id"] if task["to"] == "B" else "other-task",
                "vehicle_id": self.vehicle_id, "code": "VEHICLE_BUSY", "error": "AGV is busy",
            })

    def log_message(self, *args):
        pass


class SilentVehicle(Vehicle):
    vehicle_id = "CT-SIM-02"
    node, x, y = "P2", 48, 64


def tasks():
    return {task["id"]: task for task in lab.call(8211, "/api/state")["tasks"]}


def submit(destination, vehicle=Vehicle):
    return lab.call(8210, "/api/tasks", {
        "request_id": destination + vehicle.vehicle_id, "kind": "MOVE",
        "from": vehicle.node, "to": destination, "requested_vehicle": vehicle.vehicle_id,
    }, 201)["task"]["id"]


def main():
    lab.DATA.mkdir(parents=True)
    with http.server.ThreadingHTTPServer(("127.0.0.1", 8212), Vehicle) as agv, \
         http.server.ThreadingHTTPServer(("127.0.0.1", 8213), SilentVehicle) as silent:
        for server in (agv, silent):
            threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            lab.start("rcs", 8211)
            lab.start("central", 8210)
            rejected = submit("B")
            lab.wait(lambda: tasks()[rejected]["status"] == "FAILED", 15)
            assert tasks()[rejected]["dispatch_issue"]["code"] == "VEHICLE_BUSY"
            assert tasks()[rejected]["dispatch_issue"]["outcome"] == "REJECTED"

            uncertain = submit("A")
            lab.wait(lambda: tasks()[uncertain]["status"] == "INTERRUPTED", 15)
            assert tasks()[uncertain]["dispatch_issue"]["code"] == "DELIVERY_RESPONSE_UNVERIFIED"
            assert tasks()[uncertain]["assigned_vehicle"] == Vehicle.vehicle_id
            blocked = submit("C")
            lost = submit("C", SilentVehicle)
            lab.wait(lambda: tasks()[lost]["status"] == "INTERRUPTED", 15)
            assert tasks()[lost]["dispatch_issue"]["code"] == "DELIVERY_RESPONSE_LOST"
            time.sleep(2)
            assert tasks()[blocked]["status"] == "QUEUED"
            assert Vehicle.attempts == [rejected, uncertain, lost]

            lab.stop(8211)
            lab.start("rcs", 8211)
            assert tasks()[uncertain]["dispatch_issue"]["outcome"] == "UNKNOWN"
            assert tasks()[blocked]["status"] == "QUEUED"
            print("PASS confirmed rejection, unmatched and lost replies, no automatic resend, and persistence")
        finally:
            for port in list(lab.PROCESSES):
                lab.stop(port)
            for handle in lab.HANDLES:
                handle.close()
            agv.shutdown()
            silent.shutdown()


if __name__ == "__main__":
    main()
