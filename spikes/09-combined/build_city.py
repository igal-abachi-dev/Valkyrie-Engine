"""Builds the city for spike 9 from the OpenStreetMap slice: buildings with wall
coordinates for textures, roads with lane coordinates, raised sidewalks, trees,
rooftop water tanks and solar panels, lamps, and routes for cars, cyclists and
pedestrians. Split into 16 x 16 streaming chunks, each with a detailed and a
coarse version. All geometry and looks are made here or in the engine.
Usage: python -I build_city.py <telaviv.json> <coast.json> <city.bin>
Map data (c) OpenStreetMap contributors, ODbL."""
import bisect, json, math, random, struct, sys
from array import array

LAT, LON = 32.0779, 34.7741
MX = 111_320.0 * math.cos(math.radians(LAT))
MZ = 111_320.0
GRID, CHUNK, ORIGIN = 16, 128.0, -1024.0
DETAIL = 2.0  # metres between vertices in the detailed version
PAYLOAD = 4 << 20  # stand-in for per-chunk data a full game would stream
ROAD_WIDTH = {"primary": 14, "secondary": 12, "tertiary": 10, "residential": 7,
              "unclassified": 7, "living_street": 6, "service": 4, "pedestrian": 6,
              "footway": 2.5, "path": 2, "cycleway": 2.5, "steps": 2}
DRIVABLE = {"primary", "secondary", "tertiary", "residential", "unclassified", "living_street"}
# Materials (low byte); the rest of the word is a variant.
GROUND, ASPHALT, SIDEWALK, WALL, TOWER, ROOF, CYCLEPATH = 0, 1, 2, 3, 4, 5, 16
TREE, PALM, TANK, PANEL, FOUNTAIN, SAILBOAT, MOTORBOAT, UMBRELLA = range(8)  # prop kinds
WATER, STONE, SAND, DECK = 18, 19, 20, 21  # materials of the sea edge
SEA_LEVEL = -0.02
SHORE = 25
WASH = 28  # sea beside a breakwater, foamed by the shader

rng = random.Random(7)


class Mesh:
    def __init__(self):
        self.v, self.i, self.m = array("f"), array("I"), array("I")

    def vertex(self, p, uv):
        self.v.extend((p[0], p[1], p[2], uv[0], uv[1]))
        return len(self.v) // 5 - 1

    def tri(self, a, b, c, m):
        self.i.extend((a, b, c))
        self.m.append(m)

    def grid(self, corners, uvs, nu, nv, m):
        """A quad p00, p10, p11, p01 cut into nu x nv cells."""
        base = len(self.v) // 5
        for j in range(nv + 1):
            t = j / nv
            for k in range(nu + 1):
                s = k / nu
                w = ((1 - s) * (1 - t), s * (1 - t), s * t, (1 - s) * t)
                self.vertex([sum(w[c] * corners[c][a] for c in range(4)) for a in range(3)],
                            [sum(w[c] * uvs[c][a] for c in range(4)) for a in range(2)])
        for j in range(nv):
            for k in range(nu):
                a = base + j * (nu + 1) + k
                self.tri(a, a + 1, a + nu + 2, m)
                self.tri(a, a + nu + 2, a + nu + 1, m)


detail = [Mesh() for _ in range(GRID * GRID)]
coarse = [Mesh() for _ in range(GRID * GRID)]


def chunk_of(x, z):
    cx = min(max(int((x - ORIGIN) / CHUNK), 0), GRID - 1)
    cz = min(max(int((z - ORIGIN) / CHUNK), 0), GRID - 1)
    return cz * GRID + cx


def quad(corners, uvs, m):
    c = chunk_of(sum(p[0] for p in corners) / 4, sum(p[2] for p in corners) / 4)
    nu = max(1, min(64, math.ceil(math.dist(corners[0], corners[1]) / DETAIL)))
    nv = max(1, min(64, math.ceil(math.dist(corners[1], corners[2]) / DETAIL)))
    detail[c].grid(corners, uvs, nu, nv, m)
    coarse[c].grid(corners, uvs, 1, 1, m)


def flat_tri(points, m):
    """A horizontal triangle (roofs); texture coordinates are x, z."""
    c = chunk_of(sum(p[0] for p in points) / 3, sum(p[2] for p in points) / 3)
    a, b, d = points
    n = max(1, min(24, math.ceil(max(math.dist(a, b), math.dist(b, d), math.dist(d, a)) / (DETAIL * 2))))
    mesh, ids = detail[c], []
    for j in range(n + 1):
        for i in range(n - j + 1):
            u, v = i / n, j / n
            p = [a[k] * (1 - u - v) + b[k] * u + d[k] * v for k in range(3)]
            ids.append(mesh.vertex(p, (p[0], p[2])))
    at = lambda i, j: ids[j * (n + 1) - j * (j - 1) // 2 + i]
    for j in range(n):
        for i in range(n - j):
            mesh.tri(at(i, j), at(i + 1, j), at(i, j + 1), m)
            if i + j < n - 1:
                mesh.tri(at(i + 1, j), at(i + 1, j + 1), at(i, j + 1), m)
    flat = [coarse[c].vertex(p, (p[0], p[2])) for p in points]
    coarse[c].tri(*flat, m)


def ear_clip(pts):
    n = len(pts)
    area = sum(pts[i][0] * pts[(i + 1) % n][1] - pts[(i + 1) % n][0] * pts[i][1] for i in range(n))
    order = list(range(n)) if area > 0 else list(range(n))[::-1]
    cross = lambda a, b, c: (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    out, guard = [], 0
    while len(order) > 3 and guard < 4 * n * n:
        guard += 1
        for k in range(len(order)):
            i, j, l = order[k - 1], order[k], order[(k + 1) % len(order)]
            a, b, c = pts[i], pts[j], pts[l]
            if cross(a, b, c) <= 1e-9:
                continue
            if any(cross(a, b, pts[m]) >= 0 and cross(b, c, pts[m]) >= 0 and cross(c, a, pts[m]) >= 0
                   for m in order if m not in (i, j, l)):
                continue
            out.append((i, j, l))
            order.pop(k)
            break
        else:
            break
    if len(order) == 3:
        out.append(tuple(order))
    return out


def local(g):
    return ((g["lon"] - LON) * MX, -(g["lat"] - LAT) * MZ)


data = json.load(open(sys.argv[1], encoding="utf-8"))
props, roads, ways, footprints = [], [], [], {}

def inside(p, poly):
    hit = False
    for (x0, z0), (x1, z1) in zip(poly, poly[1:] + poly[:1]):
        if (z0 > p[1]) != (z1 > p[1]) and p[0] < x0 + (p[1] - z0) / (z1 - z0) * (x1 - x0):
            hit = not hit
    return hit


coast = json.load(open(sys.argv[2], encoding="utf-8"))
coastline, beaches, breakwaters, piers, marinas = [], [], [], [], []
for e in coast["elements"]:
    tags, g = e.get("tags", {}), e.get("geometry")
    if not g:
        continue
    pts = [local(p) for p in g]
    if tags.get("natural") == "coastline":
        coastline += list(zip(pts, pts[1:]))
    elif tags.get("natural") == "beach":
        beaches.append(pts)
    elif tags.get("man_made") in ("breakwater", "groyne"):
        breakwaters.append(pts)
    elif tags.get("man_made") == "pier":
        piers.append(pts)
    elif tags.get("leisure") == "marina":
        marinas.append(pts)
rows = {}


def is_sea(x, z):
    """West of the coastline: a ray going west from land crosses it an odd number of times."""
    key = round(z * 2)
    if key not in rows:
        h = key / 2 + 0.01
        rows[key] = sorted(a[0] + (h - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
                           for a, b in coastline if (a[1] > h) != (b[1] > h))
    return bisect.bisect_left(rows[key], x) % 2 == 0


def on_beach(x, z):
    return any(inside((x, z), poly) for poly in beaches)


# Ground, one tile per chunk. Where sea, sand and earth meet, every vertex stores its
# signed distance to the water and to the beach, and the shader cuts the edge per pixel.
REACH = 8.0
beach_edges = [(a, b) for poly in beaches for a, b in zip(poly, poly[1:] + poly[:1])]


def near_index(segments):
    index = {}
    for a, b in segments:
        for cx in range(int((min(a[0], b[0]) - REACH) // 16), int((max(a[0], b[0]) + REACH) // 16) + 1):
            for cz in range(int((min(a[1], b[1]) - REACH) // 16), int((max(a[1], b[1]) + REACH) // 16) + 1):
                index.setdefault((cx, cz), []).append((a, b))
    return index


coast_index, beach_index = near_index(coastline), near_index(beach_edges)


def distance_to(index, x, z):
    best = REACH
    for (ax, az), (bx, bz) in index.get((int(x // 16), int(z // 16)), ()):
        dx, dz = bx - ax, bz - az
        s = min(max(((x - ax) * dx + (z - az) * dz) / (dx * dx + dz * dz or 1.0), 0.0), 1.0)
        best = min(best, math.hypot(x - ax - dx * s, z - az - dz * s))
    return best


shore = {}


def shore_at(x, z):
    key = (round(x * 4), round(z * 4))
    if key not in shore:
        d_sea = distance_to(coast_index, x, z)
        d_beach = distance_to(beach_index, x, z)
        shore[key] = (d_sea if is_sea(x, z) else -d_sea, d_beach if on_beach(x, z) else -d_beach)
    return shore[key]


for c in range(GRID * GRID):
    x0, z0 = ORIGIN + (c % GRID) * CHUNK, ORIGIN + (c // GRID) * CHUNK
    probe = {(is_sea(x0 + i * 8 + 4, z0 + j * 8 + 4), on_beach(x0 + i * 8 + 4, z0 + j * 8 + 4)) for i in range(16) for j in range(16)}
    mixed = len(probe) > 1
    for mesh, cells in ((detail[c], 32), (coarse[c], 16 if mixed else 1)):
        size = CHUNK / cells
        if not mixed:
            sea, sand = next(iter(probe))
            y = SEA_LEVEL if sea else 0.0
            corners = [(x0, y, z0), (x0 + CHUNK, y, z0), (x0 + CHUNK, y, z0 + CHUNK), (x0, y, z0 + CHUNK)]
            mesh.grid(corners, [(q[0], q[2]) for q in corners], cells, cells, WATER if sea else SAND if sand else GROUND)
            continue
        for j in range(cells):
            for i in range(cells):
                x, z = x0 + i * size, z0 + j * size
                corners = [(x, SEA_LEVEL, z), (x + size, SEA_LEVEL, z), (x + size, SEA_LEVEL, z + size), (x, SEA_LEVEL, z + size)]
                mesh.grid(corners, [shore_at(q[0], q[2]) for q in corners], 1, 1, SHORE)

# A clear lot beside the start of the camera's street, for the building you can crash into.
# It needs the camera path, so the longest named street is worked out before the buildings.
drivable = [(e.get("tags", {}).get("name", ""), e["tags"]["highway"], [local(p) for p in e["geometry"]])
            for e in data["elements"]
            if e.get("geometry") and "building" not in e.get("tags", {}) and e.get("tags", {}).get("highway") in DRIVABLE]


def length(pts):
    return sum(math.dist(a, b) for a, b in zip(pts, pts[1:]))


# Camera path: the longest connected run of one named street.
by_name = {}
for name, _, pts in drivable:
    if name:
        by_name.setdefault(name, []).append(pts)
best = []
for segments in by_name.values():
    pool = [list(s) for s in segments]
    while pool:
        chain = pool.pop()
        grown = True
        while grown:
            grown = False
            for s in pool:
                if math.dist(chain[-1], s[0]) < 1:
                    chain += s[1:]
                elif math.dist(chain[-1], s[-1]) < 1:
                    chain += s[::-1][1:]
                elif math.dist(chain[0], s[-1]) < 1:
                    chain = s[:-1] + chain
                elif math.dist(chain[0], s[0]) < 1:
                    chain = s[::-1][:-1] + chain
                else:
                    continue
                pool.remove(s)
                grown = True
                break
        if not best or length(chain) > length(best):
            best = chain



def distance_to_segment(p, a, b):
    vx, vz = b[0] - a[0], b[1] - a[1]
    n = vx * vx + vz * vz
    f = max(0.0, min(1.0, ((p[0] - a[0]) * vx + (p[1] - a[1]) * vz) / n)) if n else 0.0
    return math.hypot(p[0] - a[0] - f * vx, p[1] - a[1] - f * vz)


def find_lot():
    """A spot 16 to 40 m beside the street, just ahead of where the tour starts, on no road."""
    def along(distance):
        for a, b in zip(best, best[1:]):
            d = math.dist(a, b)
            if distance <= d and d > 0:
                return a, ((b[0] - a[0]) / d, (b[1] - a[1]) / d), distance
            distance -= d
        return best[-1], (1.0, 0.0), 0.0

    begin = 0.3 * length(best)
    for ahead in range(30, 600, 5):
        a, (dx, dz), rest = along(begin + ahead)
        for off in (18, 22, 26, 30, -18, -22, -26, -30, 36, -36):
            x, z = a[0] + dx * rest - dz * off, a[1] + dz * rest + dx * off
            near = [(p, q, ROAD_WIDTH[kind] / 2 + 1.0) for _, kind, pts in drivable for p, q in zip(pts, pts[1:])
                    if abs(p[0] - x) < 250 and abs(p[1] - z) < 250]
            clear = all(distance_to_segment((x + ox, z + oz), p, q) > w
                        for p, q, w in near for ox in (-9, -4, 0, 4, 9) for oz in (-7, 0, 7, 14, 20))
            if clear and not is_sea(x, z):
                return x, z
    raise SystemExit("no free lot found")


LOT = find_lot()


def on_lot(x, z, margin=0.0):  # the building, and the run-up for a vehicle on its +z side
    return abs(x - LOT[0]) < 12 + margin and -10 - margin < z - LOT[1] < 22 + margin


def area(p):
    return abs(sum(p[i - 1][0] * p[i][1] - p[i][0] * p[i - 1][1] for i in range(len(p)))) / 2


# Larger buildings first, so that one lying inside another can be recognised.
def footprint_area(e):
    if "building" not in e.get("tags", {}) or not e.get("geometry"):
        return 0.0
    return area([local(p) for p in e["geometry"]])


accepted = {}  # 64 m cell -> (footprint, height), to drop what is hidden inside another building
walls_built = {}  # wall edge -> height already covered
buildings = 0
for e in sorted(data["elements"], key=footprint_area, reverse=True):
    tags, g = e.get("tags", {}), e.get("geometry")
    if not g:
        continue
    pts = [local(p) for p in g]
    if "building" in tags:
        if len(pts) > 1 and pts[0] == pts[-1]:
            pts = pts[:-1]
        if len(pts) < 3:
            continue
        try:
            h = float(tags.get("height", "").split()[0])
        except (ValueError, IndexError):
            try:
                h = float(tags["building:levels"]) * 3.2
            except (KeyError, ValueError):
                h = rng.randint(3, 8) * 3.2
        cx, cz = sum(p[0] for p in pts) / len(pts), sum(p[1] for p in pts) / len(pts)
        cell = (int(cx // 64), int(cz // 64))
        if any(on_lot(x, z, 1.0) for x, z in pts) or on_lot(cx, cz):
            continue
        if any(h <= other_h and inside((cx, cz), other)
               for dx in (-2, -1, 0, 1, 2) for dz in (-2, -1, 0, 1, 2)
               for other, other_h in accepted.get((cell[0] + dx, cell[1] + dz), ())):
            continue  # mapped twice, or a part that does not reach out of its building
        accepted.setdefault(cell, []).append((pts, h))
        buildings += 1
        # Overlapping outlines would put two walls or roofs in the same place, where they
        # flicker: move each building in and up by a few centimetres of its own.
        step = buildings % 9
        inward = []
        for x, z in pts:
            d = math.hypot(x - cx, z - cz) or 1.0
            inward.append((x - (x - cx) / d * 0.015 * step, z - (z - cz) / d * 0.015 * step))
        edges = [tuple(sorted((pts[i], pts[(i + 1) % len(pts)]))) for i in range(len(pts))]
        covered = [walls_built.get(k, 0.0) >= h for k in edges]
        for k in edges:
            walls_built[k] = max(walls_built.get(k, 0.0), h)
        pts = inward
        h += 0.02 * step
        variant = rng.randrange(1 << 16)
        wall = (TOWER if h > 40 else WALL) | variant << 8
        along = 0.0
        for i in range(len(pts)):
            (x0, z0), (x1, z1) = pts[i], pts[(i + 1) % len(pts)]
            d = math.hypot(x1 - x0, z1 - z0)
            if d < 0.05 or covered[i]:  # a shared wall that a taller neighbour already has
                continue
            quad([(x0, 0, z0), (x1, 0, z1), (x1, h, z1), (x0, h, z0)],
                 [(along, 0), (along + d, 0), (along + d, h), (along, h)], wall)
            along += d
        for a, b, c in ear_clip(pts):
            flat_tri([(pts[a][0], h, pts[a][1]), (pts[b][0], h, pts[b][1]), (pts[c][0], h, pts[c][1])],
                     ROOF | variant << 8)
        xs, zs = [p[0] for p in pts], [p[1] for p in pts]
        key = (int(sum(xs) / len(xs) // 32), int(sum(zs) / len(zs) // 32))
        footprints.setdefault(key, []).append(pts)
        # Rooftop water tanks and solar panels, the signature of the low blocks.
        if h < 30:
            yaw = math.atan2(pts[1][1] - pts[0][1], pts[1][0] - pts[0][0])
            for _ in range(rng.randint(2, 7)):
                for _try in range(8):
                    p = (rng.uniform(min(xs), max(xs)), rng.uniform(min(zs), max(zs)))
                    if inside(p, pts):
                        props.append((TANK, p[0], h, p[1], yaw, 1.0))
                        q = (p[0] + 1.6 * math.cos(yaw), p[1] + 1.6 * math.sin(yaw))
                        if inside(q, pts):
                            props.append((PANEL, q[0], h, q[1], yaw, 1.0))
                        break
    elif "highway" in tags and tags["highway"] in ROAD_WIDTH:
        kind = tags["highway"]
        ways.append((tags.get("name", ""), kind, pts))


def built(p):
    cx, cz = int(p[0] // 32), int(p[1] // 32)
    return any(inside(p, poly) for dx in (-1, 0, 1) for dz in (-1, 0, 1)
               for poly in footprints.get((cx + dx, cz + dz), ()))


def strip(pts, lo, hi, y, m):
    """A ribbon between two offsets from a polyline; u across, v along."""
    along = 0.0
    for (x0, z0), (x1, z1) in zip(pts, pts[1:]):
        d = math.hypot(x1 - x0, z1 - z0)
        if d < 0.05:
            continue
        nx, nz = -(z1 - z0) / d, (x1 - x0) / d
        quad([(x0 + nx * lo, y, z0 + nz * lo), (x0 + nx * hi, y, z0 + nz * hi),
              (x1 + nx * hi, y, z1 + nz * hi), (x1 + nx * lo, y, z1 + nz * lo)],
             [(lo, along), (hi, along), (hi, along + d), (lo, along + d)], m)
        along += d


def walk(pts, step, start=0.0):
    """Points every `step` metres with the heading there."""
    s = start
    for a, b in zip(pts, pts[1:]):
        d = math.dist(a, b)
        while d > 0 and s < d:
            t = s / d
            yield (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t), ((b[0] - a[0]) / d, (b[1] - a[1]) / d)
            s += step
        s -= d


def offset(pts, side):
    out = []
    for i, p in enumerate(pts):
        a, b = pts[max(i - 1, 0)], pts[min(i + 1, len(pts) - 1)]
        d = math.dist(a, b) or 1.0
        out.append((p[0] - (b[1] - a[1]) / d * side, p[1] + (b[0] - a[0]) / d * side))
    return out


pedestrian_ways, bike_ways = [], []
for n, (name, kind, pts) in enumerate(ways):
    w = ROAD_WIDTH[kind] / 2
    lift = 0.001 * (n % 17)  # keeps crossing ribbons from lying in the same plane
    if kind in DRIVABLE:
        roads.append((name, kind, pts))
        strip(pts, -w, w, 0.06 + lift, ASPHALT | int(w * 20) << 8)
        for side in (-1, 1):
            strip(pts, side * w, side * (w + 2.6), 0.04 + lift, SIDEWALK)
            pedestrian_ways.append(offset(pts, side * (w + 1.3)))
            for p, _ in walk(pts, 13.0, rng.uniform(0, 13)):
                q = offset([p, pts[-1]] if p != pts[-1] else [pts[0], p], side * (w + 2.0))[0]
                if rng.random() < (0.55 if kind in ("residential", "tertiary", "living_street") else 0.3) and not built(q) and not is_sea(*q):
                    palm = kind in ("primary", "secondary") or rng.random() < 0.08
                    props.append((PALM if palm else TREE, q[0], 0.0, q[1], rng.uniform(0, 6.3), rng.uniform(0.75, 1.25)))
    elif kind == "cycleway":
        strip(pts, -w, w, 0.09 + lift, CYCLEPATH)
        bike_ways.append(pts)
    else:
        strip(pts, -w, w, 0.02 + lift, SIDEWALK)
        pedestrian_ways.append(pts)

# Trees in the open ground, and a plain fountain in the central square.
for _ in range(5000):
    p = (rng.uniform(-1000, 1000), rng.uniform(-1000, 1000))
    if not built(p) and len(props) < 40000 and not is_sea(*p) and not on_beach(*p):
        props.append((TREE, p[0], 0.0, p[1], rng.uniform(0, 6.3), rng.uniform(0.7, 1.1)))
props.append((FOUNTAIN, 0.0, 0.0, 0.0, 0.0, 1.0))


def block(pts, low, high, m):
    """A polygon extruded from low to high: breakwaters and pier heads."""
    if pts[0] == pts[-1]:
        pts = pts[:-1]
    for i in range(len(pts)):
        (x0, z0), (x1, z1) = pts[i], pts[(i + 1) % len(pts)]
        d = math.hypot(x1 - x0, z1 - z0)
        if d > 0.05:
            quad([(x0, low, z0), (x1, low, z1), (x1, high, z1), (x0, high, z0)], [(0, low), (d, low), (d, high), (0, high)], m)
    for a, b, c in ear_clip(pts):
        flat_tri([(pts[a][0], high, pts[a][1]), (pts[b][0], high, pts[b][1]), (pts[c][0], high, pts[c][1])], m)


for pts in breakwaters:
    if len(pts) > 3 and pts[0] == pts[-1]:
        block(pts, -1.0, 1.3, STONE)
    else:
        strip(pts, -3.0, 3.0, 1.0, STONE)
def wash(a, b, out):
    """Water 1.8 m out from a wall, in pieces, only where that side is in the sea."""
    d = math.dist(a, b)
    n = max(1, math.ceil(d / 4.0))
    for k in range(n):
        (x0, z0), (x1, z1) = [(a[0] + (b[0] - a[0]) * s / n, a[1] + (b[1] - a[1]) * s / n) for s in (k, k + 1)]
        if not is_sea((x0 + x1) / 2 + out[0] * 1.2, (z0 + z1) / 2 + out[1] * 1.2):
            continue
        y = SEA_LEVEL + 0.015
        quad([(x0, y, z0), (x0 + out[0] * 1.8, y, z0 + out[1] * 1.8), (x1 + out[0] * 1.8, y, z1 + out[1] * 1.8), (x1, y, z1)],
             [(0.0, d * k / n), (1.8, d * k / n), (1.8, d * (k + 1) / n), (0.0, d * (k + 1) / n)], WASH)


for pts in breakwaters:
    closed = len(pts) > 3 and pts[0] == pts[-1]
    # Which way is outwards: the sign of the outline's area. An open line is washed on both sides.
    turn = 1.0 if sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(pts, pts[1:])) > 0 else -1.0
    for a, b in zip(pts, pts[1:]):
        d = math.dist(a, b)
        if d < 0.05:
            continue
        nx, nz = (b[1] - a[1]) / d, -(b[0] - a[0]) / d
        if closed:
            wash(a, b, (nx * turn, nz * turn))
        else:
            for side in (-1, 1):
                wash((a[0] + nx * 3.0 * side, a[1] + nz * 3.0 * side), (b[0] + nx * 3.0 * side, b[1] + nz * 3.0 * side), (nx * side, nz * side))
boats = []
for pts in piers:
    if len(pts) > 3 and pts[0] == pts[-1]:
        block(pts, -0.6, 0.45, DECK)
    else:
        strip(pts, -1.6, 1.6, 0.45, DECK)
    for side in (-1, 1):
        for p, d in walk(pts, 4.6, 2.0):
            q = (p[0] - d[1] * 6.5 * side, p[1] + d[0] * 6.5 * side)
            if is_sea(*q) and rng.random() < 0.8 and all(math.dist(q, b) > 3.6 for b in boats):
                boats.append(q)
                yaw = math.atan2(d[0] * side, -d[1] * side)
                props.append((SAILBOAT if rng.random() < 0.65 else MOTORBOAT, q[0], SEA_LEVEL, q[1], yaw, rng.uniform(0.8, 1.15)))
for _ in range(60):  # boats out on the water
    p = (rng.uniform(-1600, -650), rng.uniform(-1200, 900))
    if is_sea(*p):
        props.append((SAILBOAT, p[0], SEA_LEVEL, p[1], rng.uniform(0, 6.3), rng.uniform(1.0, 1.6)))
for poly in beaches:
    xs, zs = [p[0] for p in poly], [p[1] for p in poly]
    for i in range(int((max(xs) - min(xs)) / 6)):
        for j in range(int((max(zs) - min(zs)) / 6)):
            q = (min(xs) + i * 6 + rng.uniform(-2, 2), min(zs) + j * 6 + rng.uniform(-2, 2))
            if rng.random() < 0.18 and inside(q, poly) and not is_sea(*q) and not is_sea(q[0] - 8, q[1]):
                props.append((UMBRELLA, q[0], 0.0, q[1], rng.uniform(0, 6.3), rng.uniform(0.9, 1.1)))
# The promenade: the easternmost coast or beach point of each strip of z, moved inland.
edge = {}
for poly in beaches:
    for x, z in poly:
        key = int(z // 14)
        edge[key] = max(edge.get(key, -1e9), x)
promenade = []
for key in sorted(edge):
    q = (edge[key] + 9, key * 14 + 7)
    if -1000 < q[1] < 1000 and not is_sea(*q) and not built(q):
        promenade.append(q)


# Street lamps: evenly spread along drivable roads, alternating sides.
total = sum(length(p) for _, _, p in roads)
spacing, lamps, walked, side = total / 1600, [], total / 3200, 1
for _, kind, pts in roads:
    for p, d in walk(pts, spacing, walked):
        if len(lamps) == 1600:
            break
        off = (ROAD_WIDTH[kind] / 2 - 0.3) * side
        warm = rng.random()
        color = (1.0, 0.62, 0.28) if warm < 0.7 else (0.75, 0.85, 1.0) if warm < 0.92 else \
            rng.choice([(1.0, 0.15, 0.45), (0.1, 0.8, 1.0), (0.3, 1.0, 0.4)])
        lamps.append((p[0] - d[1] * off, 5.5, p[1] + d[0] * off, 30.0, *(c * 45.0 for c in color), 0.0))
        side = -side
    walked = (walked - length(pts)) % spacing
for i, q in enumerate(promenade):
    lamps.append((q[0], 4.5, q[1], 24.0, 45.0, 30.0, 14.0, 0.0))
    if i % 2 == 0:
        props.append((PALM, q[0] + 2.5, 0.0, q[1] + 6.0, rng.uniform(0, 6.3), rng.uniform(0.85, 1.2)))


def routes(sources, count, low, high, minimum):
    usable = [p for p in sources if length(p) > minimum]
    weights = [length(p) for p in usable]
    return [(rng.uniform(low, high), rng.uniform(0, 2 * length(p)), p)
            for p in rng.choices(usable, weights=weights, k=count)]


def nearby(sources):
    return [p for p in sources if length(p) > 40 and any(math.dist(p[0], q) < 120 for q in best)]


driving = [p for _, _, p in roads]
cars = routes(driving, 200, 6, 13, 60) + routes(nearby(driving) or driving, 80, 6, 11, 40)
cycling = bike_ways + [offset(p, ROAD_WIDTH[k] / 2 - 0.9) for _, k, p in roads]
bikes = routes(cycling, 120, 3.0, 6.0, 40) + routes(nearby(cycling) or cycling, 60, 3.0, 6.0, 40)

# Half the pedestrians walk near the middle of the camera's street.
near = [p for p in pedestrian_ways if length(p) > 20 and any(math.dist(p[0], q) < 150 for q in best)]
peds = routes(near or pedestrian_ways, 300, 0.9, 1.6, 20) + routes(pedestrian_ways, 300, 0.9, 1.6, 20)
if len(promenade) > 8:
    peds += routes([promenade[i:i + 12] for i in range(0, len(promenade) - 4, 6)], 100, 0.9, 1.5, 20)


def route_bytes(items):
    out = bytearray()
    for speed, off, pts in items:
        out += struct.pack("<Iff", len(pts), speed, off)
        for p in pts:
            out += struct.pack("<2f", *p)
    return bytes(out)


# Nothing that would stand inside the building or in the vehicle's way.
props = [q for q in props if not on_lot(q[1], q[3])]
lamps = [l for l in lamps if not on_lot(l[0], l[2])]
with open(sys.argv[3] + ".lot", "w") as f:
    f.write(f"{LOT[0]:.2f} {LOT[1]:.2f}\n")
print(f"lot {LOT[0]:.1f} {LOT[1]:.1f}")

head = struct.pack("<8I", 0x31595443, GRID * GRID, len(props), len(lamps), len(cars), len(peds), len(bikes), len(best))
tail = b"".join(struct.pack("<8f", *l) for l in lamps) + route_bytes(cars) + route_bytes(peds) + route_bytes(bikes)
tail += b"".join(struct.pack("<2f", *p) for p in best)
tail += b"".join(struct.pack("<I5f", *p) for p in props)

table_size = GRID * GRID * 32
at = (len(head) + table_size + len(tail) + 4095) // 4096 * 4096
table, blobs = bytearray(), []
for c in range(GRID * GRID):
    entry = []
    for mesh in (detail[c], coarse[c]):
        blob = mesh.v.tobytes() + mesh.i.tobytes() + mesh.m.tobytes()
        entry.append((at, len(mesh.v) // 5, len(mesh.m)))
        blobs.append((at, blob))
        at = (at + len(blob) + 4095) // 4096 * 4096
    (o, v, t), (po, pv, pt) = entry
    table += struct.pack("<QIIQII", o, v, t, po, pv, pt)

with open(sys.argv[3], "wb") as out:
    out.write(head + table + tail)
    for offset_, blob in blobs:
        out.write(b"\0" * (offset_ - out.tell()))
        out.write(blob)
    out.write(b"\0" * (at - out.tell()))
    block = random.Random(1).randbytes(PAYLOAD)  # read while streaming, then discarded
    out.write(block * (GRID * GRID))
print(f"buildings {buildings} detail_triangles {sum(len(m.m) for m in detail) / 1e6:.1f}M "
      f"coarse_triangles {sum(len(m.m) for m in coarse) / 1e3:.0f}k props {len(props)} lamps {len(lamps)} "
      f"cars {len(cars)} people {len(peds)} cyclists {len(bikes)} payload_at {at} boats {len(boats)} promenade {len(promenade)}")
