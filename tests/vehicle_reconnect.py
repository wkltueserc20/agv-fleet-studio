"""Exercise idle and moving AGV restarts against an isolated, real seven-service fleet."""
import json
import socket
import time
import v1 as h

h.DATA = h.ROOT / "run/tests" / f"vehicle-reconnect-{time.time_ns()}"
for port in range(8210, 8217):
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", port))
h.DATA.mkdir(parents=True)


def rcs():
    return h.call(8211, "/api/state")


def reading(number):
    return next(v for v in h.call(8211, "/api/snapshot")["vehicles"]
                if v["vehicle_id"] == f"CT-SIM-0{number}")


def agv(number):
    h.start("agv", 8211 + number, f"CT-SIM-0{number}")


def task(task_id):
    return next(t for t in rcs()["tasks"] if t["id"] == task_id)


def job(job_id):
    return next(j for j in h.call(8215, "/api/jobs")["jobs"] if j["id"] == job_id)


def reservations(task_id):
    return [l for l in rcs()["roads"]["reservations"] if l["task_id"] == task_id]


def moving(number, task_id):
    vehicle = h.call(8211 + number, "/api/state")
    return vehicle["active"] and vehicle["active"]["task_id"] == task_id and vehicle["road_edge"] and reservations(task_id)


def confirm(number, node, expected=200):
    return h.call(8211, "/api/sim/reconnect", {
        "vehicle_id": f"CT-SIM-0{number}", "confirmed_node": node, "confirmed": True
    }, expected=expected)


try:
    h.start("rcs", 8211)
    for i in range(1, 4):
        agv(i)
    h.start("ecs", 8216)
    h.start("wcs", 8215)
    h.start("central", 8210)
    h.wait(lambda: all(reading(i)["dispatch_eligible"] for i in range(1, 4)))
    first = reading(1)
    h.stop(8212)
    h.wait(lambda: reading(1)["dispatch_code"] == "OFFLINE")
    offline = reading(1)
    assert offline["last_valid_at"] >= first["last_valid_at"] and offline["current_node"] == "P1"
    move = h.call(8210, "/api/tasks", {"request_id": "offline-move", "kind": "MOVE",
        "from": "P1", "to": "CUT", "requested_vehicle": "CT-SIM-01"}, 201)["task"]["id"]
    time.sleep(1.2)
    assert task(move)["status"] == "QUEUED" and reading(1)["last_valid_at"] == offline["last_valid_at"]
    agv(1)
    h.wait(lambda: moving(1, move))
    assert h.call(8212, "/api/state")["boot_id"] != first["boot_id"]
    h.stop(8212)
    h.wait(lambda: reading(1)["dispatch_code"] == "OFFLINE")
    assert task(move)["status"] == "RUNNING" and reservations(move)
    agv(1)
    h.wait(lambda: task(move)["status"] == "INTERRUPTED")
    assert reading(1)["dispatch_code"] == "RECONNECT_REVIEW" and reservations(move)
    confirm(1, "P1", 409)
    assert task(move)["timing"]["completed_at"] is None
    h.call(8211, "/api/roads/recover", {"vehicle_id": "CT-SIM-01", "node": "P1"})
    h.wait(lambda: reading(1)["dispatch_eligible"])
    assert not reservations(move)
    print("PASS idle offline queues new task; matching idle restart resumes; mid-road reboot interrupts and retains reservations", flush=True)

    h.call(8211, "/api/sim/park", {"vehicle_id":"CT-SIM-03","node":"I2"})
    h.wait(lambda: reading(3)["current_node"] == "I2")
    h.stop(8214)
    h.wait(lambda: reading(3)["dispatch_code"] == "OFFLINE")
    agv(3)
    h.wait(lambda: reading(3)["dispatch_code"] == "RECONNECT_REVIEW")
    assert reading(3)["current_node"] == "I2" and reading(3)["reconnect_node"] == "P3"
    confirm(3, "I2", 409)
    confirm(3, "P3")
    h.wait(lambda: reading(3)["dispatch_eligible"])
    print("PASS changed restart location requires explicit node verification", flush=True)

    whole = h.call(8210, "/api/jobs", {"request_id":"reboot-workflow","from":"A","to":"B",
        "requested_vehicle":"CT-SIM-02"}, 201)["job"]["id"]
    h.wait(lambda: job(whole)["task_ids"])
    child = job(whole)["task_ids"][0]
    h.wait(lambda: moving(2, child))
    h.stop(8213)
    h.wait(lambda: reading(2)["dispatch_code"] == "OFFLINE")
    agv(2)
    h.wait(lambda: job(whole)["status"] == "INTERRUPTED"
           and task(child)["status"] == "INTERRUPTED", seconds=20)
    assert task(child)["status"] == "INTERRUPTED" and reservations(child)
    assert any(l["job_id"] == whole for l in rcs()["job_locks"])
    assert not any(i["job_id"] == whole for i in h.call(8216, "/api/equipment")["interactions"])
    confirm(2, "P2", 409)
    h.stop(8211)
    h.start("rcs", 8211)
    h.wait(lambda: reading(2)["dispatch_code"] == "RECONNECT_REVIEW")
    assert task(child)["status"] == "INTERRUPTED" and reservations(child)
    assert job(whole)["status"] == "INTERRUPTED"
    print("PASS full workflow reboot does not report arrival/pick/drop complete; quarantine and reservations survive RCS restart", flush=True)
finally:
    for process in h.PROCESSES.values():
        process.terminate()
    for process in h.PROCESSES.values():
        process.wait(10)
    for handle in h.HANDLES:
        handle.close()
