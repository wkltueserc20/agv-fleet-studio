"""Exercise fault delivery, retained roads, recovery, and WCS handoff gating."""
import socket
import time

import v1 as lab


def rcs():
    return lab.call(8211, "/api/state")


def car(number):
    return lab.call(8211 + number, "/api/state")


def task(task_id):
    return next(t for t in rcs()["tasks"] if t["id"] == task_id)


def job(job_id):
    return next(j for j in lab.call(8215, "/api/jobs")["jobs"] if j["id"] == job_id)


def roads(task_id):
    return [l for l in rcs()["roads"]["reservations"] if l["task_id"] == task_id]


def move(request_id, to):
    return lab.call(8210, "/api/tasks", {
        "request_id": request_id, "kind": "MOVE", "from": "P1",
        "to": to, "requested_vehicle": "CT-SIM-01",
    }, 201)["task"]["id"]


def fault(number, task_id, code, expected=200):
    return lab.call(8211 + number, "/api/sim/fault", {
        "action": "TRIGGER", "task_id": task_id, "code": code,
    }, expected)


def clear(number, task_id, expected=200):
    return lab.call(8211 + number, "/api/sim/fault", {
        "action": "CLEAR", "task_id": task_id,
    }, expected)


def moving(number, task_id):
    state = car(number)
    return state["active"] and state["active"]["task_id"] == task_id and state["road_edge"] and roads(task_id)


def main():
    for port in range(8210, 8217):
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", port))
    lab.DATA = lab.ROOT / "run/tests" / f"vehicle-fault-{time.time_ns()}"
    lab.DATA.mkdir(parents=True)
    try:
        lab.start("rcs", 8211)
        for i in range(1, 4):
            lab.start("agv", 8211 + i, f"CT-SIM-0{i}")
        for role, port in (("ecs", 8216), ("wcs", 8215), ("central", 8210)):
            lab.start(role, port)

        first = move("fault-moving", "PACK")
        lab.wait(lambda: moving(1, first), 25)
        fault(1, "wrong-task", "DRIVE_FAULT", 409)
        lab.stop(8211)
        stopped = fault(1, first, "DRIVE_FAULT")
        event = stopped["execution_fault"]
        assert event["fault"]["road_edge"] and stopped["active"] is None
        assert fault(1, first, "DRIVE_FAULT")["execution_fault"] == event
        clear(1, first, 409)
        time.sleep(1)
        assert (car(1)["x"], car(1)["y"]) == (stopped["x"], stopped["y"])

        lab.start("rcs", 8211)
        lab.wait(lambda: task(first).get("execution_fault") and not car(1)["pending_callbacks"], 25)
        assert task(first)["status"] == "INTERRUPTED" and task(first)["timing"]["completed_at"] is None
        assert task(first)["execution_fault"] == event["fault"] and roads(first)
        assert lab.call(8211, "/api/events", event)["ignored"]
        late = dict(event, status="COMPLETED", progress=100, seq=event["seq"]+1)
        late.pop("fault")
        assert lab.call(8211, "/api/events", late)["ignored"]
        recover = {"vehicle_id": "CT-SIM-01", "node": "P1"}
        lab.call(8211, "/api/roads/recover", recover, 409)
        second = move("fault-queue", "A")
        clear(1, first)
        time.sleep(1)
        assert task(second)["status"] == "QUEUED" and roads(first)
        lab.call(8211, "/api/roads/recover", recover)
        lab.wait(lambda: task(second)["status"] == "COMPLETED", 35)
        assert not roads(first)
        print("PASS mid-road stop, stored callback retry, reservations, and manual recovery", flush=True)

        whole = lab.call(8210, "/api/jobs", {
            "request_id": "fault-workflow", "from": "CUT", "to": "B",
            "requested_vehicle": "CT-SIM-02",
        }, 201)["job"]["id"]
        lab.wait(lambda: job(whole)["task_ids"], 20)
        child = job(whole)["task_ids"][0]
        lab.wait(lambda: moving(2, child), 25)
        fault(2, child, "LOCALIZATION_LOST")
        lab.wait(lambda: job(whole)["status"] == "INTERRUPTED" and task(child).get("execution_fault"), 20)
        assert "LOCALIZATION_LOST" in job(whole)["wait_reason"]
        assert not any(i["job_id"] == whole for i in lab.call(8216, "/api/equipment")["interactions"])
        assert roads(child) and any(lock["job_id"] == whole for lock in rcs()["job_locks"])
        print("PASS WCS waits for review without ECS handoff and retains the assigned vehicle", flush=True)
    finally:
        for port in list(lab.PROCESSES):
            lab.stop(port)
        for file in lab.HANDLES:
            file.close()


if __name__ == "__main__":
    main()
