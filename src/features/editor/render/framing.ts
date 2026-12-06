import * as THREE from "three";

/**
 * Camera distance from `target`, along `dir`, at which every corner of `box`
 * fits in a perspective view (`fov` vertical, in degrees). Tighter than a
 * bounding sphere for long shapes like a car. `margin` > 1 leaves some room.
 */
export function fitDistance(
  box: THREE.Box3,
  target: THREE.Vector3,
  dir: THREE.Vector3,
  fov: number,
  aspect: number,
  margin = 1.08,
): number {
  const back = dir.clone().normalize();
  const tanV = Math.tan(THREE.MathUtils.degToRad(fov / 2));
  const tanH = tanV * aspect;
  const worldUp = Math.abs(back.y) > 0.99 ? new THREE.Vector3(0, 0, 1) : new THREE.Vector3(0, 1, 0);
  const right = new THREE.Vector3().crossVectors(worldUp, back).normalize();
  const up = new THREE.Vector3().crossVectors(back, right).normalize();
  let dist = 0;
  const p = new THREE.Vector3();
  for (const x of [box.min.x, box.max.x]) {
    for (const y of [box.min.y, box.max.y]) {
      for (const z of [box.min.z, box.max.z]) {
        p.set(x, y, z).sub(target);
        // Depth in front of the camera is dist - p·back; the corner fits when
        // its lateral offsets stay within the frustum at that depth.
        const towards = p.dot(back);
        const need = Math.max(towards + Math.abs(p.dot(right)) / tanH, towards + Math.abs(p.dot(up)) / tanV);
        dist = Math.max(dist, need);
      }
    }
  }
  return Math.max(dist * margin, 0.1);
}
