# Download CC0 textures and models from Poly Haven, compress the textures with
# Microsoft's texconv, and pack everything into one file the renderer loads.
#   python -I fetch_assets.py <work dir>
# Writes <work dir>/assets.bin. Downloads are kept and not fetched twice.
import json
import pathlib
import struct
import subprocess
import sys
import urllib.request

AGENT = {"User-Agent": "cc0-asset-fetch"}
TEXCONV = "https://github.com/microsoft/DirectXTex/releases/latest/download/texconv.exe"

# name in the renderer -> Poly Haven id, metres covered by one repeat of the texture
SURFACES = [
    ("plaster", "white_plaster_02", 2.0),
    ("painted", "painted_plaster_wall", 2.5),
    ("concrete", "concrete_wall_003", 2.5),
    ("brick", "red_brick", 1.6),
    ("asphalt", "asphalt_02", 3.0),
    ("pavement", "concrete_pavement", 2.0),
    ("sand", "sand_01", 2.5),
    ("grass", "leafy_grass", 2.0),
    ("roof", "clay_roof_tiles_02", 2.0),
    ("metal", "metal_plate", 1.5),
    ("planks", "weathered_brown_planks", 1.8),
]
MODELS = ["street_lamp_01", "concrete_road_barrier", "fire_hydrant", "Barrel_01", "wooden_crate_01",
          "painted_wooden_bench", "metal_trash_can", "potted_plant_02", "covered_car"]

work = pathlib.Path(sys.argv[1])
downloads, cooked = work / "downloads", work / "cooked"
downloads.mkdir(parents=True, exist_ok=True)
cooked.mkdir(parents=True, exist_ok=True)


def get(url, to):
    if not to.exists():
        to.parent.mkdir(parents=True, exist_ok=True)
        with urllib.request.urlopen(urllib.request.Request(url, headers=AGENT), timeout=300) as r:
            data = r.read()
        to.write_bytes(data)
    return to


def inside(base, relative):
    # File names come from the server: never write outside the download folder.
    p = (base / relative).resolve()
    assert p.is_relative_to(base.resolve()), relative
    return p


def files(asset):
    return json.loads(get(f"https://api.polyhaven.com/files/{asset}", downloads / f"{asset}.files.json").read_bytes())


texconv = get(TEXCONV, work / "tool" / "texconv.exe")
textures = []
texture_sources = []  # the image each texture was made from, for loading the same art elsewhere
texture_index = {}


def compress(source, kind):
    """kind: colour (sRGB), normal or arm. Returns the texture's number."""
    key = (str(source), kind)
    if key not in texture_index:
        form = {"colour": "BC7_UNORM_SRGB", "normal": "BC5_UNORM", "arm": "BC7_UNORM"}[kind]
        out = cooked / kind
        out.mkdir(exist_ok=True)
        dds = out / (source.stem + ".dds")
        if not dds.exists():
            extra = ["-srgb"] if kind == "colour" else []
            subprocess.run([str(texconv), "-nologo", "-y", "-m", "0", "-f", form, "-dx10", *extra, "-o", str(out), str(source)],
                           check=True, stdout=subprocess.DEVNULL)
        texture_index[key] = len(textures)
        textures.append(dds.read_bytes())
        texture_sources.append(str(source.resolve()))
    return texture_index[key]


materials = []  # colour, normal, arm texture numbers, flags (1 = normal map is OpenGL style), metres per repeat

for name, asset, metres in SURFACES:
    f = files(asset)
    maps = []
    for part, kind in (("Diffuse", "colour"), ("nor_dx", "normal"), ("arm", "arm")):
        url = f[part]["2k"]["jpg"]["url"]
        maps.append(compress(get(url, downloads / asset / url.rsplit("/", 1)[1]), kind))
    materials.append((*maps, 0, metres))
    print("surface", name, asset, flush=True)

SIZES = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}
FORMATS = {5121: "B", 5123: "H", 5125: "I", 5126: "f"}


def matrix(node):
    if "matrix" in node:
        m = node["matrix"]
        return [[m[c * 4 + r] for c in range(4)] for r in range(4)]
    x, y, z, w = node.get("rotation", [0, 0, 0, 1])
    s = node.get("scale", [1, 1, 1])
    t = node.get("translation", [0, 0, 0])
    r = [[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
         [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
         [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]
    return [[r[i][0] * s[0], r[i][1] * s[1], r[i][2] * s[2], t[i]] for i in range(3)] + [[0, 0, 0, 1]]


def multiply(a, b):
    return [[sum(a[i][k] * b[k][j] for k in range(4)) for j in range(4)] for i in range(4)]


models = []
for asset in MODELS:
    g = files(asset)["gltf"]["1k"]["gltf"]
    base = downloads / asset
    path = get(g["url"], base / g["url"].rsplit("/", 1)[1])
    for relative, item in g["include"].items():
        get(item["url"], inside(base, relative))
    doc = json.loads(path.read_bytes())
    buffers = [inside(base, b["uri"]).read_bytes() for b in doc["buffers"]]

    def read(i):
        a = doc["accessors"][i]
        view = doc["bufferViews"][a["bufferView"]]
        n, code = SIZES[a["type"]], FORMATS[a["componentType"]]
        size = struct.calcsize(code) * n
        stride = view.get("byteStride", size)
        start = view.get("byteOffset", 0) + a.get("byteOffset", 0)
        data = buffers[view["buffer"]]
        return [struct.unpack_from(f"<{n}{code}", data, start + k * stride) for k in range(a["count"])]

    def image(reference, kind):
        source = doc["textures"][reference["index"]]["source"]
        return compress(inside(base, doc["images"][source]["uri"]), kind)

    local = {}

    def material(i):
        if i not in local:
            m = doc["materials"][i]
            pbr = m.get("pbrMetallicRoughness", {})
            colour = image(pbr["baseColorTexture"], "colour") if "baseColorTexture" in pbr else 0xFFFFFFFF
            normal = image(m["normalTexture"], "normal") if "normalTexture" in m else 0xFFFFFFFF
            arm = image(pbr["metallicRoughnessTexture"], "arm") if "metallicRoughnessTexture" in pbr else 0xFFFFFFFF
            local[i] = len(materials)
            materials.append((colour, normal, arm, 1, 1.0))
        return local[i]

    vertices, indices, triangle_materials = [], [], []

    def walk(i, parent):
        node = doc["nodes"][i]
        m = multiply(parent, matrix(node))
        if "mesh" in node:
            for p in doc["meshes"][node["mesh"]]["primitives"]:
                pos, nrm = read(p["attributes"]["POSITION"]), read(p["attributes"]["NORMAL"])
                uv = read(p["attributes"]["TEXCOORD_0"])
                first = len(vertices)
                for v, n, t in zip(pos, nrm, uv):
                    at = [sum(m[r][k] * v[k] for k in range(3)) + m[r][3] for r in range(3)]
                    dn = [sum(m[r][k] * n[k] for k in range(3)) for r in range(3)]
                    length = sum(c * c for c in dn) ** 0.5 or 1.0
                    vertices.append((*at, *[c / length for c in dn], *t))
                order = [i[0] for i in read(p["indices"])]
                indices.extend(first + i for i in order)
                triangle_materials.extend([material(p["material"])] * (len(order) // 3))
        for child in node.get("children", []):
            walk(child, m)

    identity = [[float(i == j) for j in range(4)] for i in range(4)]
    for root in doc["scenes"][doc.get("scene", 0)]["nodes"]:
        walk(root, identity)
    low = [min(v[k] for v in vertices) for k in range(3)]
    high = [max(v[k] for v in vertices) for k in range(3)]
    models.append((asset, vertices, indices, triangle_materials))
    print(f"model {asset}: {len(indices) // 3} triangles, size " + " x ".join(f"{h - l:.2f}" for l, h in zip(low, high)), flush=True)

with open(work / "assets.bin", "wb") as out:
    out.write(struct.pack("<4sIII", b"VASS", len(textures), len(materials), len(models)))
    for data in textures:
        out.write(struct.pack("<I", len(data)) + data)
    for m in materials:
        out.write(struct.pack("<IIIIf", *m))
    for name, vertices, indices, triangle_materials in models:
        out.write(struct.pack("<32sII", name.encode(), len(vertices), len(indices)))
        out.write(b"".join(struct.pack("<8f", *v) for v in vertices))
        out.write(struct.pack(f"<{len(indices)}I", *indices))
        out.write(struct.pack(f"<{len(triangle_materials)}I", *triangle_materials))

def source_of(i):
    return None if i == 0xFFFFFFFF else texture_sources[i]


(work / "materials.json").write_text(json.dumps(
    [{"colour": source_of(c), "normal": source_of(n), "arm": source_of(a), "gl_normal": bool(f), "metres": m}
     for c, n, a, f, m in materials], indent=1))

print(f"textures {len(textures)}, materials {len(materials)}, models {len(models)}, "
      f"compressed textures {sum(map(len, textures)) / 1e6:.0f} MB")
