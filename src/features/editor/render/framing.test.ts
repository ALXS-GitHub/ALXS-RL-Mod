import * as THREE from "three";
import { describe, expect, it } from "vitest";
import { fitDistance } from "./framing";

/** Every corner of `box` projects inside the view (NDC within ±1). */
function allCornersVisible(box: THREE.Box3, dir: THREE.Vector3, dist: number, fov: number, aspect: number) {
  const target = box.getCenter(new THREE.Vector3());
  const cam = new THREE.PerspectiveCamera(fov, aspect, 0.01, 1000);
  cam.position.copy(target).addScaledVector(dir.clone().normalize(), dist);
  cam.lookAt(target);
  cam.updateMatrixWorld();
  cam.updateProjectionMatrix();
  const p = new THREE.Vector3();
  for (const x of [box.min.x, box.max.x])
    for (const y of [box.min.y, box.max.y])
      for (const z of [box.min.z, box.max.z]) {
        p.set(x, y, z).project(cam);
        if (Math.abs(p.x) > 1.0001 || Math.abs(p.y) > 1.0001) return false;
      }
  return true;
}

describe("fitDistance", () => {
  // A car-like box: 1.2 m wide, 0.5 m tall, 2.4 m long.
  const car = new THREE.Box3(new THREE.Vector3(-0.6, 0, -1.2), new THREE.Vector3(0.6, 0.5, 1.2));
  const dir = new THREE.Vector3(0.62, 0.36, 0.7);

  for (const aspect of [0.5, 1, 2]) {
    it(`keeps every corner in view (aspect ${aspect})`, () => {
      const center = car.getCenter(new THREE.Vector3());
      const d = fitDistance(car, center, dir, 35, aspect, 1);
      expect(allCornersVisible(car, dir, d, 35, aspect)).toBe(true);
      // Tight: 10% closer crops something.
      expect(allCornersVisible(car, dir, d * 0.9, 35, aspect)).toBe(false);
    });
  }

  it("is closer than the bounding-sphere fit", () => {
    const center = car.getCenter(new THREE.Vector3());
    const sphere = car.getBoundingSphere(new THREE.Sphere());
    const sphereDist = sphere.radius / Math.sin(THREE.MathUtils.degToRad(35 / 2));
    expect(fitDistance(car, center, dir, 35, 1, 1)).toBeLessThan(sphereDist);
  });
});
