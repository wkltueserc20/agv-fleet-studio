"""Verify dispatch gating at RCS and the AGV, including a WCS-owned loaded move."""
import time

import v1 as lab


NORMAL = {"control_mode": "AUTO", "safety_state": "NORMAL", "cargo_state": "EMPTY"}


def reading():
    return next(v for v in lab.call(8211, "/api/snapshot")["vehicles"] if v["vehicle_id"] == "CT-SIM-01")


def set_readiness(**changes):
    fields = dict(NORMAL, **changes)
    assert lab.call(8212, "/api/sim/readiness", fields)["readiness"] == fields


def task(task_id):
    return next(t for t in lab.call(8211, "/api/state")["tasks"] if t["id"] == task_id)


def main():
    lab.DATA = lab.ROOT / "run/tests" / f"readiness-{time.time_ns()}"
    lab.DATA.mkdir(parents=True)
    try:
        lab.start("rcs", 8211)
        for number in range(1, 4):
            lab.start("agv", 8211 + number, f"CT-SIM-0{number}")
        lab.wait(lambda: reading()["dispatch_eligible"], 15)
        mission = {"task_id": "direct", "kind": "MOVE", "vehicle_id": "CT-SIM-01", "from": "P1", "to": "CUT"}
        for key, value, code in [
            ("control_mode", "MANUAL", "MANUAL_MODE"),
            ("control_mode", "MAINTENANCE", "MAINTENANCE_MODE"),
            ("safety_state", "PROTECTIVE_STOP", "PROTECTIVE_STOP"),
            ("safety_state", "EMERGENCY_STOP", "EMERGENCY_STOP"),
            ("cargo_state", "UNKNOWN", "CARGO_UNKNOWN"),
            ("cargo_state", "LOADED", "CARGO_LOADED"),
        ]:
            set_readiness(**{key: value})
            lab.wait(lambda: reading()["dispatch_code"] == code, 8)
            assert lab.call(8212, "/api/missions", mission, 409)["code"] == code
        lab.stop(8212)
        lab.start("agv", 8212, "CT-SIM-01")
        assert lab.call(8212, "/api/state")["readiness"]["cargo_state"] == "LOADED"
        lab.wait(lambda: reading()["dispatch_code"] == "CARGO_LOADED", 10)

        set_readiness()
        profile = {"display_name": "CT-SIM-01", "model": "SIM-LIFT"}
        request = {"request_id": "low-battery", "kind": "MOVE", "from": "P1", "to": "A", "requested_vehicle": "CT-SIM-01"}
        rejected = lab.call(8211, "/api/tasks", dict(request, allow_loaded=True), 403)
        assert rejected["error"]
        lab.call(8212, "/api/sim/profile", dict(profile, battery=20))
        lab.wait(lambda: reading()["dispatch_eligible"], 8)
        print("PASS control mode, safety and cargo codes, car-side acceptance and persisted settings", flush=True)

        lock = {"job_id": "readiness-owned-job", "requested_vehicle": "CT-SIM-01", "from": "P1"}
        lab.call(8211, "/api/job-lock", lock, source="wcs")
        set_readiness(cargo_state="LOADED")
        lab.wait(lambda: reading()["dispatch_code"] == "CARGO_LOADED", 8)
        lab.call(8211, "/api/job-lock", dict(lock, job_id="next-job"), 409, source="wcs")
        owned = lab.call(8211, "/api/tasks", dict(request, request_id="owned-load",
                         job_id=lock["job_id"], allow_loaded=True), 201, source="wcs")["task"]["id"]
        lab.wait(lambda: task(owned)["status"] == "COMPLETED", 35)
        assert task(owned)["assigned_vehicle"] == "CT-SIM-01"
        print("PASS loaded car blocked for a new job, assigned WCS vehicle completes its owned move", flush=True)
    finally:
        for port in list(lab.PROCESSES):
            lab.stop(port)
        for file in lab.HANDLES:
            file.close()


if __name__ == "__main__":
    main()
