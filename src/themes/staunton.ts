// Pezzi 3D procedurali in stile Staunton: solidi di rotazione (tornio) con profili spline, merli, croce, corona e cavallo estruso.
// Le geometrie sono condivise tra tutti i pezzi dello stesso tipo; l'altezza segue le proporzioni reali (re ≈ 1,75 caselle).
import * as THREE from "three";
import { RoundedBoxGeometry } from "three/examples/jsm/geometries/RoundedBoxGeometry.js";
import { mergeVertices } from "three/examples/jsm/utils/BufferGeometryUtils.js";

export type PType = "p" | "n" | "b" | "r" | "q" | "k";
type Pt = [number, number];

function lathe(points: Pt[], divisions = 6, seg = 64): THREE.BufferGeometry {
  const curve = new THREE.SplineCurve(points.map(([r, y]) => new THREE.Vector2(r, y)));
  const pts = curve.getPoints(points.length * divisions).map((p) => new THREE.Vector2(Math.max(0, p.x), p.y));
  const g = new THREE.LatheGeometry(pts, seg);
  g.computeVertexNormals();
  return g;
}
const sphere = (r: number, y: number, sy = 1, x = 0): THREE.BufferGeometry => { const g = new THREE.SphereGeometry(r, 40, 28); g.scale(1, sy, 1); g.translate(x, y, 0); return g; };
const box = (w: number, h: number, d: number, x: number, y: number, z: number, ry = 0): THREE.BufferGeometry => { const g: THREE.BufferGeometry = new RoundedBoxGeometry(w, h, d, 3, Math.min(w, h, d) * 0.22); if (ry) g.rotateY(ry); g.translate(x, y, z); return g; };

/** Anello (toro) orizzontale: modanature, colletti. */
const ring = (r: number, tube: number, y: number): THREE.BufferGeometry => { const g = new THREE.TorusGeometry(r, tube, 14, 56); g.rotateX(Math.PI / 2); g.translate(0, y, 0); return g; };
// eslint-disable-next-line
const cone = (r: number, h: number, x: number, y: number, z: number, tiltX = 0, tiltZ = 0): THREE.BufferGeometry => { const g = new THREE.ConeGeometry(r, h, 18); g.translate(0, h / 2, 0); g.rotateX(tiltX); g.rotateZ(tiltZ); g.translate(x, y, z); return g; };
/** Fonde i vertici (spigoli morbidi) e ricalcola le normali: l'estrusione esce a facce piatte. */
function smooth(g: THREE.BufferGeometry): THREE.BufferGeometry {
  g.deleteAttribute("uv"); g.deleteAttribute("normal");
  const m = mergeVertices(g, 1e-4); m.computeVertexNormals(); return m;
}

/** Base comune a tutti i pezzi: zoccolo con doppia modanatura. */
const BASE: Pt[] = [[0, 0], [0.37, 0], [0.395, 0.022], [0.395, 0.05], [0.35, 0.075], [0.345, 0.1], [0.3, 0.125], [0.25, 0.15], [0.22, 0.175], [0, 0.175]];
const baseParts = (): THREE.BufferGeometry[] => [lathe(BASE), ring(0.352, 0.022, 0.095)];

const cache = new Map<PType, THREE.BufferGeometry[]>();

/** Cavallo: testa e collo come solido "a tubo" lungo una spina curva, con sezioni ellittiche che si restringono verso il muso.
 *  Il pezzo guarda verso +x. Ogni sezione è (x, y, semiasse nel piano, semiasse in z). */
type Sec = [number, number, number, number];
const SPINE: Sec[] = [
  [0.0, 0.1, 0.31, 0.25], [0.0, 0.34, 0.285, 0.225], [-0.02, 0.58, 0.245, 0.195], [-0.01, 0.82, 0.21, 0.175], [0.05, 1.02, 0.2, 0.165],
  [0.17, 1.03, 0.175, 0.152], [0.3, 0.9, 0.145, 0.125], [0.4, 0.77, 0.128, 0.112], [0.465, 0.67, 0.1, 0.09],
];
function spineSamples(n: number): { c: THREE.Vector2; nrm: THREE.Vector2; wn: number; wz: number }[] {
  const curve = new THREE.CatmullRomCurve3(SPINE.map(([x, y]) => new THREE.Vector3(x, y, 0)), false, "centripetal");
  const out: { c: THREE.Vector2; nrm: THREE.Vector2; wn: number; wz: number }[] = [];
  for (let i = 0; i <= n; i++) {
    const u = i / n, p = curve.getPointAt(u), t = curve.getTangentAt(u);
    const f = u * (SPINE.length - 1), k = Math.min(SPINE.length - 2, Math.floor(f)), r = f - k;
    const A = SPINE[k]!, B = SPINE[k + 1]!;
    out.push({ c: new THREE.Vector2(p.x, p.y), nrm: new THREE.Vector2(-t.y, t.x), wn: A[2] + (B[2] - A[2]) * r, wz: A[3] + (B[3] - A[3]) * r });
  }
  return out;
}
function knightHead(): THREE.BufferGeometry {
  const N = 48, M = 36, S = spineSamples(N);
  const pos: number[] = [], idx: number[] = [];
  const ringAt = (c: THREE.Vector2, nrm: THREE.Vector2, wn: number, wz: number, tx: number, ty: number, adv: number) => {
    for (let j = 0; j < M; j++) { const a = (j / M) * Math.PI * 2; pos.push(c.x + nrm.x * wn * Math.cos(a) + tx * adv, c.y + nrm.y * wn * Math.cos(a) + ty * adv, wz * Math.sin(a)); }
  };
  S.forEach((q) => ringAt(q.c, q.nrm, q.wn, q.wz, 0, 0, 0));
  // calotta del muso: anelli che si chiudono in un punto lungo la tangente finale
  const last = S[N]!, tx = last.nrm.y, ty = -last.nrm.x;
  for (let e = 1; e <= 6; e++) { const u = e / 6, sc = Math.sqrt(Math.max(0, 1 - u * u)); ringAt(last.c, last.nrm, last.wn * sc, last.wz * sc, tx, ty, last.wn * 0.9 * u); }
  const rings = N + 1 + 6;
  for (let i = 0; i < rings - 1; i++) for (let j = 0; j < M; j++) { const a = i * M + j, b = i * M + ((j + 1) % M), c = (i + 1) * M + j, d = (i + 1) * M + ((j + 1) % M); idx.push(a, c, b, b, c, d); }
  const g = new THREE.BufferGeometry(); g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3)); g.setIndex(idx); g.computeVertexNormals();
  return g;
}
/** Criniera: una pinna continua con bordo a onde lungo il dorso di collo e testa. */
const knightMane = (): THREE.BufferGeometry[] => {
  const S = spineSamples(60), from = 4, to = 38, inner: THREE.Vector2[] = [], outer: THREE.Vector2[] = [];
  for (let i = from; i <= to; i++) {
    const q = S[i]!, back = q.nrm.x < 0 ? q.nrm : q.nrm.clone().multiplyScalar(-1), t = (i - from) / (to - from);
    const taper = Math.sin(Math.PI * Math.min(1, t * 1.15 + 0.05)); // si chiude in cima e in basso
    inner.push(q.c.clone().addScaledVector(back, q.wn * 0.85));
    outer.push(q.c.clone().addScaledVector(back, q.wn * 0.85 + (0.035 + 0.04 * Math.abs(Math.sin(t * Math.PI * 7))) * (0.4 + 0.6 * taper)));
  }
  const sh = new THREE.Shape([...inner, ...outer.reverse()]);
  const g = new THREE.ExtrudeGeometry(sh, { depth: 0.07, bevelEnabled: true, bevelSize: 0.022, bevelThickness: 0.03, bevelSegments: 4, curveSegments: 4 });
  g.translate(0, 0, -0.035);
  return [smooth(g)];
};

/** Geometrie (una per parte) del pezzo. Tutte condividono il materiale del pezzo; `eye` è il materiale scuro degli occhi/feritoia. */
export function pieceParts(type: PType): THREE.BufferGeometry[] {
  const hit = cache.get(type); if (hit) return hit;
  let parts: THREE.BufferGeometry[];
  switch (type) {
    case "p":
      parts = [...baseParts(), lathe([[0.22, 0.12], [0.17, 0.26], [0.125, 0.45], [0.112, 0.54]]), ring(0.15, 0.03, 0.43),
        lathe([[0.11, 0.5], [0.21, 0.55], [0.225, 0.6], [0.17, 0.645], [0.1, 0.66]]), ring(0.2, 0.022, 0.58), sphere(0.178, 0.775)];
      break;
    case "r":
      parts = [...baseParts(), lathe([[0.22, 0.12], [0.2, 0.24], [0.172, 0.5], [0.165, 0.66]]), ring(0.19, 0.028, 0.34),
        lathe([[0.17, 0.62], [0.255, 0.7], [0.285, 0.78], [0.285, 0.9], [0.0, 0.9]], 5), ring(0.27, 0.024, 0.7),
        ...Array.from({ length: 6 }, (_, i) => { const a = (i / 6) * Math.PI * 2 + Math.PI / 6; return box(0.17, 0.2, 0.13, Math.sin(a) * 0.222, 0.995, Math.cos(a) * 0.222, a); })];
      break;
    case "b":
      parts = [...baseParts(), lathe([[0.22, 0.12], [0.18, 0.3], [0.125, 0.62], [0.105, 0.78]]), ring(0.16, 0.03, 0.4), lathe([[0.1, 0.72], [0.205, 0.78], [0.22, 0.83], [0.13, 0.88], [0.1, 0.9]]), ring(0.2, 0.022, 0.8),
        sphere(0.166, 1.04, 1.5), ring(0.065, 0.02, 1.3), sphere(0.058, 1.38)];
      break;
    case "q":
      parts = [...baseParts(), lathe([[0.22, 0.12], [0.2, 0.32], [0.14, 0.82], [0.115, 0.98]]), ring(0.17, 0.03, 0.42), ring(0.145, 0.025, 0.7),
        lathe([[0.11, 0.92], [0.25, 0.99], [0.268, 1.05], [0.13, 1.12]]), ring(0.255, 0.024, 1.0),
        lathe([[0.12, 1.08], [0.24, 1.22], [0.285, 1.34], [0.25, 1.38], [0.0, 1.38]], 5),
        ...Array.from({ length: 9 }, (_, i) => { const a = (i / 9) * Math.PI * 2; return sphere(0.05, 1.42).translate(Math.sin(a) * 0.262, 0, Math.cos(a) * 0.262); }), sphere(0.085, 1.5), ring(0.1, 0.02, 1.4)];
      break;
    case "k":
      parts = [...baseParts(), lathe([[0.22, 0.12], [0.2, 0.34], [0.145, 0.9], [0.12, 1.06]]), ring(0.18, 0.03, 0.45), ring(0.15, 0.026, 0.78),
        lathe([[0.115, 1.0], [0.26, 1.07], [0.278, 1.13], [0.135, 1.2]]), ring(0.268, 0.024, 1.08),
        lathe([[0.125, 1.16], [0.25, 1.3], [0.265, 1.44], [0.12, 1.5], [0.0, 1.5]], 5), ring(0.262, 0.022, 1.4),
        box(0.1, 0.36, 0.1, 0, 1.69, 0), box(0.27, 0.1, 0.1, 0, 1.73, 0)];
      break;
    case "n":
    default:
      parts = [...baseParts(), lathe([[0.22, 0.12], [0.2, 0.17], [0.2, 0.22]], 4), knightHead(), ...knightMane(),
        cone(0.055, 0.15, 0.03, 1.14, 0.1, -0.15, 0.4), cone(0.055, 0.15, 0.03, 1.14, -0.1, 0.15, 0.4)];
  }
  cache.set(type, parts);
  return parts;
}

/** Occhi e feritoie: piccole parti scure applicate sopra alcuni pezzi. */
export function detailParts(type: PType): THREE.BufferGeometry[] {
  if (type === "n") {
    const eye = (z: number) => sphere(0.031, 1.0, 1, 0.2).translate(0, 0, z);
    const nostril = (z: number) => sphere(0.03, 0.665, 1.3, 0.455).translate(0, 0, z);
    return [eye(0.128), eye(-0.128), nostril(0.058), nostril(-0.058)];
  }
  if (type === "b") { const g = new THREE.BoxGeometry(0.035, 0.2, 0.42); g.rotateZ(-0.7); g.translate(0.02, 1.07, 0); return [g]; }
  return [];
}

export const PIECE_HEIGHT: Record<PType, number> = { p: 0.95, n: 1.35, b: 1.45, r: 1.07, q: 1.58, k: 1.82 };
