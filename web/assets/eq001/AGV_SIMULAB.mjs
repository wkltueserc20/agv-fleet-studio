// Uses GLTFLoader results from the host's existing THREE instance.
export function bindCarrier(agvGltf, carrierGltf, scene) {
  const root = agvGltf.scene.getObjectByName("AGV_ROOT");
  const carrier = carrierGltf.scene.getObjectByName("CARRIER_ROOT");
  const seat = root?.getObjectByName("Load_Attachment_Point");
  if (!root || !carrier || !seat) throw new Error("AGV or carrier datum missing");
  scene.attach(carrier);

  function attach() {
    seat.add(carrier);
    carrier.position.set(0, 0, 0);
    carrier.quaternion.identity();
    carrier.scale.set(1, 1, 1);
    carrier.updateMatrixWorld(true);
  }

  function release() {
    scene.attach(carrier); // Retain the world pose while removing it from the fork.
  }

  function aligned(toleranceM = 0.025) {
    if (carrier.parent === seat) return true;
    const carrierPosition = carrier.getWorldPosition(carrier.position.clone());
    const forkPosition = seat.getWorldPosition(seat.position.clone());
    return carrierPosition.distanceTo(forkPosition) <= toleranceM;
  }

  return { root, carrier, seat, attach, release, aligned };
}
