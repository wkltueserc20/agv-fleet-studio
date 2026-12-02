"""Verify distance-based energy and the RCS response to a depleted AGV."""
import time

import charging
import v1 as lab
from vehicle_fault import car, move, moving, roads, task


def main():
    lab.DATA = lab.ROOT / "run/tests" / f"energy-{time.time_ns()}"
    lab.DATA.mkdir(parents=True)
    try:
        lab.start("rcs", 8211)
        for number in range(1, 4):
            lab.start("agv", 8211 + number, f"CT-SIM-0{number}")
        for role, port in (("ecs", 8216), ("wcs", 8215), ("central", 8210)):
            lab.start(role, port)
        lab.wait(lambda: charging.fleet(1)["dispatch_eligible"], 15)
        assert car(1)["distance_traveled"] == 0
        time.sleep(1)
        assert car(1)["battery_percent"] == 85

        task_id = move("energy-test", "PACK")
        lab.wait(lambda: moving(1, task_id) and car(1)["distance_traveled"] > 5, 25)
        lab.call(8212, "/api/control", {"paused": True})
        paused = car(1)
        spent = paused["distance_traveled"] * 0.05
        assert abs(85 - paused["battery_percent"] - spent) < .02
        assert paused["battery"] == int(paused["battery_percent"])
        time.sleep(1)
        assert car(1)["distance_traveled"] == paused["distance_traveled"]
        assert car(1)["battery_percent"] == paused["battery_percent"]

        charging.power(1, 1)
        lab.call(8212, "/api/control", {"paused": False})
        lab.wait(lambda: car(1)["execution_fault"] and task(task_id)["status"] == "INTERRUPTED", 25)
        stopped = car(1)
        assert stopped["battery_percent"] == 0
        assert abs(stopped["distance_traveled"] - paused["distance_traveled"] - 20) < .02
        assert stopped["execution_fault"]["fault"]["code"] == "BATTERY_DEPLETED"
        assert roads(task_id) and task(task_id)["timing"]["completed_at"] is None
        time.sleep(1)
        assert (car(1)["x"], car(1)["y"]) == (stopped["x"], stopped["y"])
        print("PASS distance-based energy, pause, depletion, stopped position and retained road lease", flush=True)
    finally:
        for port in list(lab.PROCESSES):
            lab.stop(port)
        for handle in lab.HANDLES:
            handle.close()


if __name__ == "__main__":
    main()
