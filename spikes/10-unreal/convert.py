# Turns the scene exported by spike 9 (combined.exe export) into what Unreal can import:
# one glTF file per mesh and a description of placements, materials, lights and camera.
#   python -I convert.py <scene.bin> <materials.json> <out dir>
# Spike 9 is y-up in metres, Unreal z-up in centimetres: (x, y, z) -> (x, z, y) * 100.
import json
import math
import pathlib
import struct
import sys
from array import array

# Surface textures, in the order spike 9 packs them.
PLASTER, PAINTED, CONCRETE, BRICK, ASPHALT, PAVEMENT, SAND, GRASS, ROOF, METAL, PLANKS = range(11)

WALLS = [(0.72, 0.70, 0.64), (0.66, 0.58, 0.44), (0.80, 0.78, 0.74), (0.60, 0.42, 0.36),
         (0.56, 0.55, 0.52), (0.70, 0.55, 0.28), (0.74, 0.73, 0.70), (0.52, 0.47, 0.40)]
PAINT = [(0.75, 0.76, 0.78), (0.03, 0.03, 0.035), (0.55, 0.04, 0.03), (0.04, 0.12, 0.45), (0.45, 0.46, 0.5), (0.8, 0.55, 0.03)]
CLOTH = [(0.55, 0.06, 0.05), (0.05, 0.10, 0.35), (0.45, 0.45, 0.43), (0.05, 0.05, 0.06), (0.10, 0.28, 0.12), (0.50, 0.36, 0.06)]
SKIN = [(0.55, 0.34, 0.24), (0.47, 0.28, 0.19), (0.40, 0.23, 0.16), (0.33, 0.19, 0.13), (0.27, 0.15, 0.11), (0.22, 0.12, 0.08)]
UMBRELLA = [(0.75, 0.08, 0.05), (0.05, 0.22, 0.65), (0.85, 0.62, 0.05), (0.06, 0.45, 0.30), (0.8, 0.8, 0.78)]


def surface(index, metres, tint, metal=-1.0, rough=-1.0):
    tint = list(tint) if isinstance(tint, (tuple, list)) else [tint] * 3
    return {"master": "surface", "surface": index, "metres": metres, "tint": tint, "metal": metal, "rough": rough}


def flat(colour, rough=0.8, metal=0.0, night=(0, 0, 0), day=(0, 0, 0)):
    colour = list(colour) if isinstance(colour, (tuple, list)) else [colour] * 3
    return {"master": "flat", "colour": colour, "rough": rough, "metal": metal, "night": list(night), "day": list(day)}


def material(kind, v, tint):
    """The same choice combined.hlsl makes: returns (name, description)."""
    variant = v ^ tint
    if kind == 26:
        return f"model{v}", {"master": "model", "material": v}
    if kind == 25:
        return "shore", {"master": "shore"}
    if kind == 0:
        return "ground", surface(PAVEMENT, 3.0, 0.75)
    if kind == 1:
        return f"road{v}", {"master": "road", "half": v / 20.0}
    if kind == 2:
        return "sidewalk", surface(PAVEMENT, 2.0, (1.0, 0.86, 0.8))
    if kind == 16:
        return "cyclelane", surface(ASPHALT, 3.0, (0.8, 2.4, 1.4))
    if kind == 3:
        pick, band = variant & 7, (variant >> 3) & 1
        if pick == 3:
            tex, metres, colour = BRICK, 1.6, [1.0] * 3
        elif pick in (1, 5):
            tex, metres, colour = PAINTED, 2.5, [c * 1.5 for c in WALLS[pick]]
        else:
            tex, metres, colour = PLASTER, 2.0, [c * 1.35 for c in WALLS[pick]]
        return f"wall{variant & 15}", {"master": "wall", "surface": tex, "metres": metres, "tint": colour, "band": band, "seed": (variant & 15) * 7}
    if kind == 4:
        frame = (0.68, 0.70, 0.72) if variant & 1 else (0.22, 0.25, 0.30)
        return f"tower{variant & 1}", {"master": "tower", "surface": METAL, "tint": [c * 2 for c in frame], "seed": (variant & 1) * 31}
    if kind == 5:
        return "concrete", surface(CONCRETE, 2.5, 1.07)
    if kind == 6:
        return "tank", surface(METAL, 1.5, 2.2, metal=0.5)
    if kind == 7:
        return "solar", flat((0.02, 0.03, 0.09), rough=0.12)
    if kind == 8:
        return "trunk", surface(PLANKS, 1.2, 0.6)
    if kind == 9:
        k = (tint & 255) % 37 * 4 // 37
        a, b, mix = (0.05, 0.12, 0.03), (0.12, 0.22, 0.05), (k + 0.5) / 4
        return f"leaves{k}", {"master": "leaves", "colour": [x + (y - x) * mix for x, y in zip(a, b)]}
    if kind == 10:
        return f"paint{tint % 6}", flat(PAINT[tint % 6], rough=0.22, metal=0.35)
    if kind == 11:
        return f"skin{tint % 6}", flat(SKIN[tint % 6])
    if kind == 12:
        k = (tint + (v & 7) * 2) % 6
        return f"cloth{k}", flat(CLOTH[k])
    if kind == 13:
        return "dark", flat(0.06)
    if kind == 14:
        return "crate", surface(PLANKS, 1.8, 1.0)
    if kind == 15:
        return "headlight", flat(0.1, night=(1.0, 0.95, 0.8), day=(0.3, 0.3, 0.3))
    if kind == 17:
        return "taillight", flat(0.1, night=(0.8, 0.02, 0.01), day=(0.15, 0, 0))
    if kind == 18:
        return "sea", flat((0.006, 0.035, 0.045), rough=0.05)
    if kind == 19:
        return "rock", surface(CONCRETE, 3.0, 1.1)
    if kind == 20:
        return "sand", surface(SAND, 2.5, 1.2)
    if kind == 21:
        return "pier", surface(PLANKS, 1.8, 1.0)
    if kind == 22:
        return ("hull_blue", flat((0.06, 0.12, 0.35))) if tint % 4 == 0 else ("hull_white", flat((0.82, 0.82, 0.80)))
    if kind == 23:
        return "sail", flat((0.85, 0.84, 0.78))
    if kind == 24:
        return f"umbrella{tint % 5}", flat(UMBRELLA[tint % 5])
    return f"other{kind}", flat(0.3)


def write_glb(path, primitives):
    """primitives: list of (slot name, positions, normals, uvs) with three vertices per triangle."""
    blob = bytearray()
    views, accessors, prims, materials = [], [], [], []

    def add(values, kind, components, bounds=False):
        offset = len(blob)
        blob.extend(array("f", values).tobytes())
        views.append({"buffer": 0, "byteOffset": offset, "byteLength": len(blob) - offset, "target": 34962})
        a = {"bufferView": len(views) - 1, "componentType": 5126, "count": len(values) // components, "type": kind}
        if bounds:
            a["min"] = [min(values[i::components]) for i in range(components)]
            a["max"] = [max(values[i::components]) for i in range(components)]
        accessors.append(a)
        return len(accessors) - 1

    for name, positions, normals, uvs in primitives:
        materials.append({"name": name, "doubleSided": True})
        prims.append({"attributes": {"POSITION": add(positions, "VEC3", 3, True), "NORMAL": add(normals, "VEC3", 3),
                                     "TEXCOORD_0": add(uvs, "VEC2", 2)}, "material": len(materials) - 1})
    doc = {"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0, "name": path.stem}],
           "meshes": [{"name": path.stem, "primitives": prims}], "materials": materials, "buffers": [{"byteLength": len(blob)}],
           "bufferViews": views, "accessors": accessors}
    head = json.dumps(doc, separators=(",", ":")).encode()
    head += b" " * (-len(head) % 4)
    blob += b"\0" * (-len(blob) % 4)
    with open(path, "wb") as out:
        out.write(struct.pack("<4sII", b"glTF", 2, 12 + 8 + len(head) + 8 + len(blob)))
        out.write(struct.pack("<I4s", len(head), b"JSON") + head)
        out.write(struct.pack("<I4s", len(blob), b"BIN\0") + bytes(blob))


def unreal_placement(m):
    """3x4 row-major spike matrix -> Unreal location, the three local axes and their scale."""
    column = [(m[c], m[4 + c], m[8 + c]) for c in range(3)]
    axes, scale = [], []
    for c in (0, 2, 1):  # Unreal y is spike z, Unreal z is spike y
        x, y, z = column[c]
        length = math.sqrt(x * x + y * y + z * z) or 1.0
        axes.append([x / length, z / length, y / length])
        scale.append(length)
    return {"at": [m[3] * 100, m[11] * 100, m[7] * 100], "axes": axes, "scale": scale}


def foliage_png(path, size=1024):
    """Spike 9's generated leaf pattern (main.cpp, texture layer 5), so both use the same art."""
    import zlib

    def hashed(x, y, s):
        h = (x * 374761393 + y * 668265263 + s * 2246822519) & 0xffffffff
        h = ((h ^ (h >> 13)) * 1274126177) & 0xffffffff
        return ((h ^ (h >> 16)) & 0xffff) / 65535.0

    def lattice(cells, s):
        grid = [[hashed(a, b, s) for a in range(cells)] for b in range(cells)]
        steps = []
        for n in range(size):
            f = n / size * cells
            i = int(f)
            t = f - i
            steps.append((i % cells, (i + 1) % cells, t * t * (3 - 2 * t)))
        return grid, steps

    first, second = lattice(48, 12), lattice(96, 13)
    rows = bytearray()
    for y in range(size):
        lines = []
        for grid, steps in (first, second):
            a, b, t = steps[y]
            lines.append(([p + (q - p) * t for p, q in zip(grid[a], grid[b])], steps))
        rows.append(0)
        for x in range(size):
            k = 1.0
            for line, steps in lines:
                a, b, t = steps[x]
                k *= line[a] + (line[b] - line[a]) * t
            k = 0.35 + 1.3 * k + 0.3 * hashed(x, y, 5)
            rows.append(max(0, min(255, int(k * 127.5))))

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 0, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(bytes(rows), 6)) + chunk(b"IEND", b""))


def main():
    scene, materials_json, out = map(pathlib.Path, sys.argv[1:4])
    (out / "mesh").mkdir(parents=True, exist_ok=True)
    data = scene.read_bytes()
    at = 0

    def take(fmt):
        nonlocal at
        values = struct.unpack_from("<" + fmt, data, at)
        at += struct.calcsize("<" + fmt)
        return values

    meshes, used, triangles = [], {}, 0
    for _ in range(take("I")[0]):
        name = take("32s")[0].split(b"\0")[0].decode()
        nv, nt = take("II")
        vertices = array("f", data[at:at + nv * 20])
        at += nv * 20
        indices = array("I", data[at:at + nt * 12])
        at += nt * 12
        words = array("I", data[at:at + nt * 4])
        at += nt * 4
        triangles += nt
        slots = {}
        for t in range(nt):
            word = words[t]
            positions, normals, uvs = slots.setdefault((word & 255, word >> 8), (array("f"), array("f"), array("f")))
            corner = [indices[t * 3 + k] * 5 for k in range(3)]
            a, b, c = (vertices[i:i + 3] for i in corner)
            e1 = [b[k] - a[k] for k in range(3)]
            e2 = [c[k] - a[k] for k in range(3)]
            n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]]
            length = math.sqrt(sum(x * x for x in n)) or 1.0
            n = [x / length for x in n]
            for i in corner:
                positions.extend(vertices[i:i + 3])
                normals.extend(n)
                uvs.extend(vertices[i + 3:i + 5])
        keys = list(slots)
        write_glb(out / "mesh" / f"{name}.glb", [(f"slot{n}", *slots[k]) for n, k in enumerate(keys)])
        meshes.append({"name": name, "slots": keys, "triangles": nt})

    groups = {}
    for _ in range(take("I")[0]):
        mesh, tint, *m = take("II12f")
        names = []
        for kind, v in meshes[mesh]["slots"]:
            key, description = material(kind, v, tint)
            used[key] = description
            names.append(key)
        groups.setdefault((mesh, tuple(names)), []).append(unreal_placement(m))

    lights = []
    for _ in range(take("I")[0]):
        x, y, z, radius, r, g, b, _pad = take("8f")
        peak = max(r, g, b, 1e-6)
        lights.append({"at": [x * 100, z * 100, y * 100], "radius": radius * 100, "candela": peak, "colour": [r / peak, g / peak, b / peak]})
    ex, ey, ez, yaw, pitch = take("5f")
    sun = []
    for _ in range(3):
        d = take("3f")
        colour = take("3f")
        sun.append({"to_sun": [d[0], d[2], d[1]], "colour": list(colour)})
    assert at == len(data), (at, len(data))

    description = {
        "camera": {"at": [ex * 100, ez * 100, ey * 100], "yaw": math.degrees(yaw), "pitch": math.degrees(pitch),
                   "fov": math.degrees(2 * math.atan(0.75))},
        "sun": sun, "lights": lights, "meshes": [{"name": m["name"], "slots": len(m["slots"])} for m in meshes],
        "groups": [{"mesh": mesh, "materials": list(names), "placements": p} for (mesh, names), p in groups.items()],
        "materials": used, "textures": json.loads(materials_json.read_text()),
    }
    (out / "scene.json").write_text(json.dumps(description))
    foliage_png(out / "foliage.png")
    print(f"meshes {len(meshes)} ({triangles / 1e6:.2f} M triangles), groups {len(groups)}, materials {len(used)}, lights {len(lights)}")


if __name__ == "__main__":
    main()
