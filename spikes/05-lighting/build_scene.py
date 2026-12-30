"""Turn the OpenStreetMap slice into a binary scene: extruded buildings, road
strips, 800 street lamps, 200 cars (each carries one light) and a camera path.
Usage: python -I build_scene.py <telaviv.json> <scene.bin>"""
import json, math, random, struct, sys

LAT, LON = 32.0779, 34.7741
MX = 111_320.0 * math.cos(math.radians(LAT))
MZ = 111_320.0
ROAD_WIDTH = {"primary": 14, "secondary": 12, "tertiary": 10, "residential": 7,
              "unclassified": 7, "living_street": 6, "service": 4, "pedestrian": 6,
              "footway": 2.5, "path": 2, "cycleway": 2.5, "steps": 2}
DRIVABLE = {"primary", "secondary", "tertiary", "residential", "unclassified", "living_street"}
GROUND, ROAD, WALL, ROOF, CAR = range(5)
STATIC_LAMPS, CARS = 800, 200

rng = random.Random(7)
data = json.load(open(sys.argv[1], encoding="utf-8"))
verts, idx, mats = [], [], []


def vertex(p):
    verts.append(p)
    return len(verts) - 1


def tri(a, b, c, m):
    idx.extend((a, b, c))
    mats.append(m)


def quad(p0, p1, p2, p3, m):
    a, b, c, d = map(vertex, (p0, p1, p2, p3))
    tri(a, b, c, m)
    tri(a, c, d, m)


def local(g):
    return ((g["lon"] - LON) * MX, -(g["lat"] - LAT) * MZ)


def ear_clip(pts):
    """Triangulate a simple polygon; returns index triples."""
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


quad((-1200, 0, -1200), (1200, 0, -1200), (1200, 0, 1200), (-1200, 0, 1200), GROUND)

roads = []
for e in data["elements"]:
    tags = e.get("tags", {})
    g = e.get("geometry")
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
        for i in range(len(pts)):
            (x0, z0), (x1, z1) = pts[i], pts[(i + 1) % len(pts)]
            quad((x0, 0, z0), (x1, 0, z1), (x1, h, z1), (x0, h, z0), WALL)
        ids = [vertex((x, h, z)) for x, z in pts]
        for a, b, c in ear_clip(pts):
            tri(ids[a], ids[b], ids[c], ROOF)
    elif "highway" in tags and tags["highway"] in ROAD_WIDTH:
        kind = tags["highway"]
        w = ROAD_WIDTH[kind] / 2
        y = 0.03 if kind in DRIVABLE else 0.02
        for (x0, z0), (x1, z1) in zip(pts, pts[1:]):
            d = math.hypot(x1 - x0, z1 - z0)
            if d < 0.01:
                continue
            nx, nz = -(z1 - z0) / d * w, (x1 - x0) / d * w
            quad((x0 + nx, y, z0 + nz), (x1 + nx, y, z1 + nz), (x1 - nx, y, z1 - nz), (x0 - nx, y, z0 - nz), ROAD)
        if kind in DRIVABLE:
            roads.append((tags.get("name", ""), kind, pts))

static_tris = len(mats)


def length(pts):
    return sum(math.dist(a, b) for a, b in zip(pts, pts[1:]))


def at(pts, s):
    for a, b in zip(pts, pts[1:]):
        d = math.dist(a, b)
        if s <= d and d > 0:
            t = s / d
            return a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, (b[0] - a[0]) / d, (b[1] - a[1]) / d
        s -= d
    a, b = pts[-2], pts[-1]
    d = math.dist(a, b) or 1.0
    return b[0], b[1], (b[0] - a[0]) / d, (b[1] - a[1]) / d


# Street lamps: evenly spread along drivable roads, alternating sides.
total = sum(length(p) for _, _, p in roads)
spacing = total / STATIC_LAMPS
lamps, walked, side = [], spacing / 2, 1
for _, kind, pts in roads:
    n = length(pts)
    while walked < n and len(lamps) < STATIC_LAMPS:
        x, z, dx, dz = at(pts, walked)
        off = (ROAD_WIDTH[kind] / 2 - 0.3) * side
        warm = rng.random()
        color = (1.0, 0.62, 0.28) if warm < 0.7 else (0.75, 0.85, 1.0) if warm < 0.9 else \
            rng.choice([(1.0, 0.15, 0.45), (0.1, 0.8, 1.0), (0.3, 1.0, 0.4)])
        lamps.append((x - dz * off, 5.5, z + dx * off, 30.0, *(c * 45.0 for c in color), 0.0))
        side = -side
        walked += spacing
    walked -= n
while len(lamps) < STATIC_LAMPS:
    lamps.append(lamps[rng.randrange(len(lamps))])

# Car mesh: body and cabin boxes, nose towards +x, in local space.
car_first = len(mats)


def box(x0, y0, z0, x1, y1, z1):
    p = lambda i, j, k: (x1 if i else x0, y1 if j else y0, z1 if k else z0)
    for f in (((0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)), ((0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1)),
              ((0, 0, 0), (0, 1, 0), (0, 1, 1), (0, 0, 1)), ((1, 0, 0), (1, 1, 0), (1, 1, 1), (1, 0, 1)),
              ((0, 1, 0), (1, 1, 0), (1, 1, 1), (0, 1, 1)), ((0, 0, 0), (1, 0, 0), (1, 0, 1), (0, 0, 1))):
        quad(*(p(*c) for c in f), CAR)


box(-2.2, 0.3, -0.9, 2.2, 0.95, 0.9)
box(-1.3, 0.95, -0.8, 0.8, 1.55, 0.8)
car_tris = len(mats) - car_first

long_roads = [(n, k, p) for n, k, p in roads if length(p) > 60]
cars = []
for i in range(CARS):
    _, _, pts = long_roads[rng.randrange(len(long_roads))]
    cars.append((rng.uniform(6, 14), rng.uniform(0, 2 * length(pts)), pts))

# Camera path: the longest connected run of one named street.
by_name = {}
for name, _, pts in roads:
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
        if length(chain) > length(best) if best else True:
            best = chain

with open(sys.argv[2], "wb") as out:
    out.write(struct.pack("<8I", 0x454E4353, len(verts), len(idx), static_tris, car_tris, len(lamps), len(cars), len(best)))
    for v in verts:
        out.write(struct.pack("<3f", *v))
    out.write(struct.pack(f"<{len(idx)}I", *idx))
    out.write(struct.pack(f"<{len(mats)}I", *mats))
    for lamp in lamps:
        out.write(struct.pack("<8f", *lamp))
    for speed, offset, pts in cars:
        out.write(struct.pack("<Iff", len(pts), speed, offset))
        for p in pts:
            out.write(struct.pack("<2f", *p))
    for p in best:
        out.write(struct.pack("<2f", *p))
print(f"vertices {len(verts)} static_tris {static_tris} car_tris {car_tris} "
      f"lamps {len(lamps)} cars {len(cars)} camera_path_m {length(best):.0f}")
