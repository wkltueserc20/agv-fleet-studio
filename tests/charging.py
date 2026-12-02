"""Exercise configurable thresholds, production priority and charger exclusivity."""
import time

import v1 as lab

POLICY = {"forced_below": 20, "general_below": 35, "target": 45}


def power(number, battery):
    lab.call(8211 + number, "/api/sim/profile", {
        "battery": battery, "display_name": f"CT-SIM-0{number}", "model": "SIM-LIFT",
    })


def state():
    return lab.call(8211, "/api/state")


def fleet(number):
    return next(v for v in lab.call(8211, "/api/snapshot")["vehicles"] if v["vehicle_id"] == f"CT-SIM-0{number}")


def cycles():
    return state()["charging"]["cycles"]


def cycle(number):
    return next((c for c in cycles() if c["vehicle_id"] == f"CT-SIM-0{number}"), {})


def work(request, number):
    return lab.call(8211, "/api/tasks", {
        "request_id": request, "from": "P2", "to": "A", "kind": "MOVE",
        "requested_vehicle": f"CT-SIM-0{number}",
    }, 201)["task"]["id"]


def task(task_id):
    return next(t for t in state()["tasks"] if t["id"] == task_id)


def charger_holders():
    return {l["vehicle_id"] for node in state()["stations"]["stations"]
            for l in node["reservations"] if l["stage"] == "charger"}


def main():
    lab.DATA = lab.ROOT / "run/tests" / f"charging-{time.time_ns()}"
    lab.DATA.mkdir(parents=True)
    try:
        lab.start("rcs", 8211)
        for number in range(1, 4):
            lab.start("agv", 8211 + number, f"CT-SIM-0{number}")
        for role, port in (("ecs", 8216), ("wcs", 8215), ("central", 8210)):
            lab.start(role, port)
        lab.wait(lambda: all(fleet(i)["dispatch_eligible"] for i in range(1, 4)), 15)
        assert lab.call(8211, "/api/charging/policy")["policy"] == dict(POLICY, target=80)
        lab.call(8211, "/api/charging/policy", dict(POLICY, general_below=20), 400)
        assert lab.call(8211, "/api/charging/policy", POLICY)["policy"] == POLICY
        lab.call(8211, "/api/sim/park", {"vehicle_id": "CT-SIM-03", "node": "CHG1"})

        # A general-charge candidate remains available while a production order waits.
        lab.call(8213, "/api/control", {"paused": True})
        pending = work("priority", 2)
        power(1, 28)
        lab.wait(lambda: fleet(1)["battery"] == 28, 8)
        time.sleep(1.3)
        assert fleet(1)["dispatch_eligible"] and not cycles() and task(pending)["status"] == "QUEUED"
        lab.call(8211, "/api/cancel/" + pending, {})
        lab.wait(lambda: cycle(1).get("station") == "CHG2", 12)
        assert "CT-SIM-01" not in state()["charging"]["forced"]
        lab.wait(lambda: not cycle(1) and fleet(1)["dispatch_eligible"], 85)
        assert 35 <= fleet(1)["battery_percent"] < 45
        assert fleet(1)["current_node"] not in ("CHG1", "CHG2")
        lab.call(8213, "/api/control", {"paused": False})
        print("PASS general charge preserves production priority and frees the station after leaving", flush=True)

        lab.call(8211, "/api/dispatch", {"enabled": False})
        power(1, 18)
        power(2, 18)
        lab.wait(lambda: len(state()["charging"]["forced"]) == 2, 10)
        # Crossing back above 20% alone cannot erase an established forced charge.
        power(2, 26)
        waiting = work("forced-work", 2)
        lab.call(8211, "/api/dispatch", {"enabled": True})
        lab.wait(lambda: cycle(1).get("station") == "CHG2", 12)
        assert not cycle(2) and task(waiting)["status"] == "QUEUED"
        assert charger_holders() == {"CT-SIM-01"}
        assert fleet(3)["current_node"] == "CHG1"
        lab.wait(lambda: cycle(1).get("stage") == "LEAVING", 60)
        assert 35 <= fleet(1)["battery_percent"] <= 45
        assert charger_holders() == {"CT-SIM-01"}
        assert not fleet(1)["dispatch_eligible"] and task(waiting)["status"] == "QUEUED"
        lab.wait(lambda: cycle(2).get("station") == "CHG2", 55)
        assert not cycle(1) and charger_holders() == {"CT-SIM-02"}
        assert task(waiting)["status"] == "QUEUED"
        lab.wait(lambda: not cycle(2) and task(waiting)["status"] != "QUEUED", 85)
        assert 35 <= fleet(2)["battery_percent"] < 45 and not charger_holders()
        print("PASS both forced requests use the single free station in turn, with target and exit gating", flush=True)
    finally:
        for port in list(lab.PROCESSES):
            lab.stop(port)
        for file in lab.HANDLES:
            file.close()


if __name__ == "__main__":
    main()
