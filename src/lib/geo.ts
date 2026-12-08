// Country outlines for the map backdrop: Natural Earth (public domain) via the world-atlas TopoJSON, shipped with
// the app so the map works offline. 50 m is used zoomed out, 10 m once you get close.
export type Land = { bbox: [number, number, number, number]; rings: Float32Array[] }[];

type Topo = { transform: { scale: [number, number]; translate: [number, number] }; arcs: number[][][]; objects: { countries: { geometries: { type: string; arcs: any }[] } } };

function decode(t: Topo): Land {
  const { scale: [kx, ky], translate: [tx, ty] } = t.transform;
  const arcs = t.arcs.map((a) => {
    let x = 0, y = 0;
    return a.map(([dx, dy]) => [(x += dx) * kx + tx, (y += dy) * ky + ty] as [number, number]);
  });
  const ring = (idx: number[]) => {
    const pts: [number, number][] = [];
    for (const i of idx) {
      const a = i < 0 ? [...arcs[~i]].reverse() : arcs[i];
      for (let j = pts.length ? 1 : 0; j < a.length; j++) pts.push(a[j]);
    }
    return pts;
  };
  return t.objects.countries.geometries.map((g) => {
    const polys: number[][][] = g.type === 'Polygon' ? [g.arcs] : g.type === 'MultiPolygon' ? g.arcs : [];
    const rings: Float32Array[] = [];
    const bbox: [number, number, number, number] = [180, 90, -180, -90];
    for (const p of polys) for (const r of p) {
      const pts = ring(r), f = new Float32Array(pts.length * 2);
      pts.forEach(([x, y], i) => { f[i * 2] = x; f[i * 2 + 1] = y; bbox[0] = Math.min(bbox[0], x); bbox[1] = Math.min(bbox[1], y); bbox[2] = Math.max(bbox[2], x); bbox[3] = Math.max(bbox[3], y); });
      rings.push(f);
    }
    return { bbox, rings };
  });
}

const cache: Record<string, Promise<Land>> = {};
export const loadLand = (res: '50m' | '10m'): Promise<Land> =>
  (cache[res] ??= fetch(`/geo/countries-${res}.json`).then((r) => r.json()).then(decode));
