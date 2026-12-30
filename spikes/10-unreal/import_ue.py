# Runs inside Unreal's editor (commandlet). Builds the spike 9 scene from convert.py's
# output: textures, meshes, materials, and one level each for night, sunset and day.
#   UnrealEditor-Cmd.exe Spike10.uproject -run=pythonscript -script=import_ue.py
# with VALK_SCENE set to the folder that holds scene.json.
import json
import os
import pathlib

import unreal

SOURCE = pathlib.Path(os.environ["VALK_SCENE"])
scene = json.loads((SOURCE / "scene.json").read_text())
tools = unreal.AssetToolsHelpers.get_asset_tools()
assets = unreal.EditorAssetLibrary
mel = unreal.MaterialEditingLibrary
failures = []


def note(text):
    unreal.log("VALK " + text)


def check(ok, what):
    if not ok:
        failures.append(what)
        unreal.log_warning("VALK failed: " + what)


def import_files(jobs):
    """jobs: (file, destination folder, asset name). Returns the imported objects per job."""
    tasks, todo, results = [], [], [None] * len(jobs)
    for n, (filename, folder, name) in enumerate(jobs):
        have = assets.list_assets(folder, recursive=True) if assets.does_directory_exist(folder) else []
        # Imported by an earlier run: textures sit directly in their folder, meshes have one each.
        mine = [p for p in have if p.rsplit(".", 1)[-1] == name]
        if mine:
            results[n] = [unreal.load_asset(p) for p in mine]
            continue
        todo.append(n)
        task = unreal.AssetImportTask()
        task.filename = str(filename)
        task.destination_path = folder
        task.destination_name = name
        task.automated = True
        task.replace_existing = True
        task.save = True
        tasks.append(task)
    if tasks:
        tools.import_asset_tasks(tasks)
    for n, task in zip(todo, tasks):
        results[n] = [unreal.load_asset(p) for p in task.imported_object_paths]
    return results


# ---- Textures: the same source images spike 9 compressed ----
KINDS = {"colour": (unreal.TextureCompressionSettings.TC_DEFAULT, True),
         "normal": (unreal.TextureCompressionSettings.TC_NORMALMAP, False),
         "arm": (unreal.TextureCompressionSettings.TC_MASKS, False)}
wanted = {}
for m in scene["textures"]:
    for kind in KINDS:
        if m[kind] and (m[kind], kind) not in wanted:
            wanted[(m[kind], kind)] = (f"T{len(wanted)}_{kind}", kind == "normal" and m["gl_normal"])
results = import_files([(path, "/Game/Tex", name) for (path, _), (name, _) in wanted.items()])
textures = {}
for (key, (_, flip)), imported in zip(wanted.items(), results):
    tex = next((a for a in imported if isinstance(a, unreal.Texture2D)), None)
    check(tex, f"texture {key}")
    if not tex:
        continue
    compression, srgb = KINDS[key[1]]
    tex.set_editor_property("compression_settings", compression)
    tex.set_editor_property("srgb", srgb)
    tex.set_editor_property("flip_green_channel", bool(flip))
    assets.save_loaded_asset(tex)
    textures[key] = tex
note(f"textures {len(textures)}")
foliage = next((a for a in import_files([(SOURCE / "foliage.png", "/Game/Tex", "T_Foliage")])[0] if isinstance(a, unreal.Texture2D)), None)
check(foliage, "foliage texture")
foliage.set_editor_property("srgb", False)
foliage.set_editor_property("compression_settings", unreal.TextureCompressionSettings.TC_GRAYSCALE)
assets.save_loaded_asset(foliage)


def surface_texture(index, kind):
    return textures.get((scene["textures"][index][kind], kind))


# ---- Parent materials ----
def new_material(name, world_normal):
    if assets.does_asset_exist("/Game/Mat/" + name):
        assets.delete_asset("/Game/Mat/" + name)
    m = tools.create_asset(name, "/Game/Mat", unreal.Material, unreal.MaterialFactoryNew())
    m.set_editor_property("two_sided", True)
    m.set_editor_property("tangent_space_normal", not world_normal)
    m.set_editor_property("used_with_instanced_static_meshes", True)
    m.set_editor_property("used_with_nanite", True)
    return m


def node(m, cls, **properties):
    e = mel.create_material_expression(m, getattr(unreal, "MaterialExpression" + cls))
    for key, value in properties.items():
        e.set_editor_property(key, value)
    return e


def wire(a, b, pin, out=""):
    check(mel.connect_material_expressions(a, out, b, pin), f"wire to {pin}")


def output(a, prop, out=""):
    check(mel.connect_material_property(a, out, getattr(unreal.MaterialProperty, "MP_" + prop)), f"output {prop}")


FLOATS = {1: unreal.CustomMaterialOutputType.CMOT_FLOAT1, 2: unreal.CustomMaterialOutputType.CMOT_FLOAT2,
          3: unreal.CustomMaterialOutputType.CMOT_FLOAT3}


def custom(m, size, code, **inputs):
    """inputs: name -> expression, or (expression, output name)."""
    pins = []
    for name in inputs:
        pin = unreal.CustomInput()
        pin.set_editor_property("input_name", name)
        pins.append(pin)
    e = node(m, "Custom", code=code, output_type=FLOATS[size], inputs=pins)
    for name, source in inputs.items():
        source, out = source if isinstance(source, tuple) else (source, "")
        wire(source, e, name, out)
    return e


def scalar(m, name, value=0.0):
    return node(m, "ScalarParameter", parameter_name=name, default_value=value)


def vector(m, name, value=(0.5, 0.5, 0.5)):
    return node(m, "VectorParameter", parameter_name=name, default_value=unreal.LinearColor(*value, 1.0))


def night_value(m):
    # Set per level on each component: 1 night, 0.6 sunset, 0 day.
    return node(m, "ScalarParameter", parameter_name="Night", default_value=1.0, use_custom_primitive_data=True, primitive_data_index=0)


SAMPLERS = {"colour": unreal.MaterialSamplerType.SAMPLERTYPE_COLOR, "normal": unreal.MaterialSamplerType.SAMPLERTYPE_NORMAL,
            "arm": unreal.MaterialSamplerType.SAMPLERTYPE_MASKS}


def sample(m, name, kind, uv, default=0):
    e = node(m, "TextureSampleParameter2D", parameter_name=name, texture=surface_texture(default, kind), sampler_type=SAMPLERS[kind])
    wire(uv, e, "UVs")
    return e


# Flat projection along the face, as spike 9 does (its y is Unreal's z).
PLANE = """
float3 p = P / 100.0; float3 n = normalize(N);
bool level = abs(n.z) > 0.7;
float3 T = level ? normalize(float3(1, 0, 0) - n * n.x) : normalize(cross(n, float3(0, 0, 1)));
float3 B = level ? normalize(float3(0, 1, 0) - n * n.y) : float3(0, 0, -1);
"""
UV_CODE = PLANE + "return (level ? p.xy : float2(dot(p, T), -p.z)) / metres;"
BUMP = PLANE + "return normalize(n * t.z + T * t.x + B * t.y) * side;"


def planar(m, metres):
    pos, normal = node(m, "WorldPosition"), node(m, "VertexNormalWS")
    uv = custom(m, 2, UV_CODE, P=pos, N=normal, metres=metres)
    return pos, normal, uv


def surface_master():
    m = new_material("M_Surface", True)
    pos, normal, uv = planar(m, scalar(m, "metres", 2.0))
    colour, bumps, arm = (sample(m, k, k, uv) for k in ("colour", "normal", "arm"))
    output(custom(m, 3, "return c * tint;", c=(colour, "RGB"), tint=vector(m, "tint", (1, 1, 1))), "BASE_COLOR")
    output(custom(m, 1, "return v < 0 ? a : v;", a=(arm, "G"), v=scalar(m, "rough", -1)), "ROUGHNESS")
    output(custom(m, 1, "return v < 0 ? a : v;", a=(arm, "B"), v=scalar(m, "metal", -1)), "METALLIC")
    output(arm, "AMBIENT_OCCLUSION", "R")
    output(custom(m, 3, BUMP, P=pos, N=normal, t=(bumps, "RGB"), side=node(m, "TwoSidedSign")), "NORMAL")
    return m


WINDOW = """
float2 cell = float2(uv.x / 2.9, uv.y / 3.2), in_ = frac(cell);
bool window = band > 0.5 ? (in_.y > 0.42 && in_.y < 0.80 && in_.x > 0.06) : (in_.x > 0.24 && in_.x < 0.74 && in_.y > 0.34 && in_.y < 0.80);
window = window && uv.y > 0.6;
bool frame_ = in_.x < 0.28 || abs(in_.x - 0.5) < 0.015;
"""
HASH = "frac(sin(dot(floor(cell{scale}) + seed, float2(127.1, 311.7))) * 43758.5453)"


def wall_master():
    m = new_material("M_Wall", True)
    pos, normal, uv = planar(m, scalar(m, "metres", 2.0))
    own = node(m, "TextureCoordinate")
    band, seed = scalar(m, "band"), scalar(m, "seed")
    colour, bumps, arm = (sample(m, k, k, uv) for k in ("colour", "normal", "arm"))
    tinted = custom(m, 3, "return c * tint;", c=(colour, "RGB"), tint=vector(m, "tint", (1, 1, 1)))
    output(custom(m, 3, WINDOW + """
float3 w = wall;
if (band > 0.5 && in_.y < 0.16) w *= 1.12;
if (in_.y < 0.04) w *= 0.6;
if (window) return frame_ ? float3(0.35, 0.34, 0.32) : float3(0.03, 0.045, 0.06);
return uv.y < 0.6 ? w * 0.55 : w;""", uv=own, band=band, wall=tinted), "BASE_COLOR")
    output(custom(m, 1, WINDOW + "return window ? (frame_ ? 0.45 : 0.04) : r;", uv=own, band=band, r=(arm, "G")), "ROUGHNESS")
    output(custom(m, 3, WINDOW + "float lit = " + HASH.format(scale="") + """;
if (!window || frame_ || lit >= 0.3 * night) return 0;
return lerp(float3(1.0, 0.68, 0.32), float3(0.6, 0.75, 1.0), step(0.24, lit)) * (0.07 + 0.2 * frac(lit * 17));""",
                  uv=own, band=band, seed=seed, night=night_value(m)), "EMISSIVE_COLOR")
    bump = custom(m, 3, BUMP, P=pos, N=normal, t=(bumps, "RGB"), side=node(m, "TwoSidedSign"))
    output(custom(m, 3, WINDOW + "return window ? normalize(N) * side : bump;", uv=own, band=band, bump=bump, N=normal,
                  side=node(m, "TwoSidedSign")), "NORMAL")
    return m


def tower_master():
    m = new_material("M_Tower", False)
    own = node(m, "TextureCoordinate")
    uv = custom(m, 2, "return uv / 1.5;", uv=own)
    colour, arm = (sample(m, k, k, uv, 9) for k in ("colour", "arm"))
    frame = "float2 cell = float2(uv.x / 1.5, uv.y / 3.6), in_ = frac(cell); bool frame_ = in_.x < 0.14 || in_.y < 0.10 || in_.y > 0.92;\n"
    output(custom(m, 3, frame + "return frame_ ? c * tint : float3(0.015, 0.03, 0.05);", uv=own, c=(colour, "RGB"),
                  tint=vector(m, "tint", (1, 1, 1))), "BASE_COLOR")
    output(custom(m, 1, frame + "return frame_ ? r : 0.03;", uv=own, r=(arm, "G")), "ROUGHNESS")
    output(custom(m, 1, frame + "return frame_ ? 0.8 : 0.0;", uv=own), "METALLIC")
    output(custom(m, 3, frame + "float lit = " + HASH.format(scale=" * float2(0.25, 1)") + """;
if (frame_ || lit >= 0.35 * night) return 0;
return lerp(float3(0.9, 0.95, 1.0), float3(1.0, 0.75, 0.45), step(0.22, lit)) * 0.13;""",
                  uv=own, seed=scalar(m, "seed"), night=night_value(m)), "EMISSIVE_COLOR")
    return m


def road_master():
    m = new_material("M_Road", True)
    pos, normal, uv = planar(m, node(m, "Constant", r=3.0))
    own = node(m, "TextureCoordinate")
    colour, bumps, arm = (sample(m, k, k, uv, 4) for k in ("colour", "normal", "arm"))
    output(custom(m, 3, """
float dash = step(frac(uv.y / 6.0), 0.55) * step(abs(uv.x), 0.09);
float edge = step(abs(abs(uv.x) - (half_ - 0.35)), 0.07);
return lerp(c, 0.55, saturate(dash + edge));""", uv=own, c=(colour, "RGB"), half_=scalar(m, "half", 5.0)), "BASE_COLOR")
    output(arm, "ROUGHNESS", "G")
    output(arm, "AMBIENT_OCCLUSION", "R")
    output(custom(m, 3, BUMP, P=pos, N=normal, t=(bumps, "RGB"), side=node(m, "TwoSidedSign")), "NORMAL")
    return m


def shore_master():
    m = new_material("M_Shore", False)
    own = node(m, "TextureCoordinate")
    _, _, uv = planar(m, node(m, "Constant", r=2.5))
    sand = sample(m, "sand", "colour", uv, 6)
    paving = sample(m, "paving", "colour", uv, 5)
    output(custom(m, 3, """
if (uv.x > 0) return float3(0.006, 0.035, 0.045);
if (uv.y > 0 || uv.x > -5) return s * 1.2 * lerp(0.55, 1.0, saturate((-uv.x - 1.1) / 1.5));
return q * 0.75;""", uv=own, s=(sand, "RGB"), q=(paving, "RGB")), "BASE_COLOR")
    output(custom(m, 1, "return uv.x > 0 ? 0.05 : lerp(0.2, 0.9, saturate((-uv.x - 1.1) / 1.5));", uv=own), "ROUGHNESS")
    return m


def flat_master():
    m = new_material("M_Flat", False)
    output(vector(m, "colour"), "BASE_COLOR")
    output(scalar(m, "rough", 0.8), "ROUGHNESS")
    output(scalar(m, "metal", 0.0), "METALLIC")
    output(custom(m, 3, "return night > 0.01 ? after : day;", night=night_value(m), after=vector(m, "night_glow", (0, 0, 0)),
                  day=vector(m, "day_glow", (0, 0, 0))), "EMISSIVE_COLOR")
    return m


def leaves_master():
    # Spike 9: colour * pattern(world position), 2 m per repeat, stored as half brightness.
    m = new_material("M_Leaves", False)
    where = node(m, "WorldPosition")
    uv = custom(m, 2, "return (p.xy + p.zz) / 200.0;", p=where)
    leaf = node(m, "TextureSample", texture=foliage, sampler_type=unreal.MaterialSamplerType.SAMPLERTYPE_LINEAR_GRAYSCALE)
    wire(uv, leaf, "UVs")
    output(custom(m, 3, "return colour * leaf * 2.0;", colour=vector(m, "colour"), leaf=(leaf, "R")), "BASE_COLOR")
    output(scalar(m, "rough", 0.8), "ROUGHNESS")
    return m


def model_master():
    m = new_material("M_Model", False)
    uv = node(m, "TextureCoordinate")
    colour, bumps, arm = (sample(m, k, k, uv) for k in ("colour", "normal", "arm"))
    output(colour, "BASE_COLOR", "RGB")
    output(bumps, "NORMAL", "RGB")
    output(arm, "AMBIENT_OCCLUSION", "R")
    output(arm, "ROUGHNESS", "G")
    output(arm, "METALLIC", "B")
    return m


masters = {"surface": surface_master(), "wall": wall_master(), "tower": tower_master(), "road": road_master(),
           "shore": shore_master(), "flat": flat_master(), "leaves": leaves_master(), "model": model_master()}
for m in masters.values():
    mel.recompile_material(m)
    assets.save_loaded_asset(m)
note("parent materials built")


def instance(name, spec):
    if assets.does_asset_exist("/Game/Mat/MI_" + name):
        assets.delete_asset("/Game/Mat/MI_" + name)
    mi = tools.create_asset("MI_" + name, "/Game/Mat", unreal.MaterialInstanceConstant, unreal.MaterialInstanceConstantFactoryNew())
    mel.set_material_instance_parent(mi, masters[spec["master"]])

    def number(key, value):
        mel.set_material_instance_scalar_parameter_value(mi, key, float(value))

    def colour(key, value):
        mel.set_material_instance_vector_parameter_value(mi, key, unreal.LinearColor(*value, 1.0))

    def maps(index, kinds=("colour", "normal", "arm")):
        for kind in kinds:
            tex = surface_texture(index, kind)
            if tex:
                mel.set_material_instance_texture_parameter_value(mi, kind, tex)

    master = spec["master"]
    if master == "surface":
        maps(spec["surface"])
        number("metres", spec["metres"])
        colour("tint", spec["tint"])
        number("rough", spec["rough"])
        number("metal", spec["metal"])
    elif master == "wall":
        maps(spec["surface"])
        for key in ("metres", "band", "seed"):
            number(key, spec[key])
        colour("tint", spec["tint"])
    elif master == "tower":
        maps(spec["surface"], ("colour", "arm"))
        colour("tint", spec["tint"])
        number("seed", spec["seed"])
    elif master == "road":
        number("half", spec["half"])
    elif master == "leaves":
        colour("colour", spec["colour"])
    elif master == "flat":
        colour("colour", spec["colour"])
        number("rough", spec["rough"])
        number("metal", spec["metal"])
        colour("night_glow", spec["night"])
        colour("day_glow", spec["day"])
    elif master == "model":
        maps(spec["material"])
    assets.save_loaded_asset(mi)
    return mi


materials = {name: instance(name, spec) for name, spec in scene["materials"].items()}
note(f"material instances {len(materials)}")

# ---- Meshes ----
results = import_files([(SOURCE / "mesh" / f"{m['name']}.glb", "/Game/Mesh/" + m["name"], m["name"]) for m in scene["meshes"]])
meshes, slot_order = [], []
for info, imported in zip(scene["meshes"], results):
    mesh = next((a for a in imported if isinstance(a, unreal.StaticMesh)), None)
    check(mesh, "mesh " + info["name"])
    meshes.append(mesh)
    order = {}
    if mesh:
        for index, slot in enumerate(mesh.static_materials):
            order[str(slot.material_slot_name)] = index
        # Interchange already built these with Nanite.
    slot_order.append(order)
note(f"meshes {sum(1 for m in meshes if m)} of {len(meshes)}")

# ---- Levels ----
levels = unreal.get_editor_subsystem(unreal.LevelEditorSubsystem)
actors = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
subobjects = unreal.get_engine_subsystem(unreal.SubobjectDataSubsystem)
handles = unreal.SubobjectDataBlueprintFunctionLibrary


def add_component(actor, cls):
    root = subobjects.k2_gather_subobject_data_for_instance(actor)[0]
    handle, reason = subobjects.add_new_subobject(unreal.AddNewSubobjectParams(parent_handle=root, new_class=cls))
    check(str(reason) == "", f"add component: {reason}")
    return handles.get_object(handles.get_data(handle))


def transform(p):
    x, y, z = (unreal.Vector(*axis) for axis in p["axes"])
    rotation = unreal.MathLibrary.make_rotation_from_axes(x, y, z)
    return unreal.Transform(unreal.Vector(*p["at"]), rotation, unreal.Vector(*p["scale"]))


def spawn(cls, at=(0, 0, 0), rotation=None):
    return actors.spawn_actor_from_class(cls, unreal.Vector(*at), rotation or unreal.Rotator())


def movable(component):
    component.set_editor_property("mobility", unreal.ComponentMobility.MOVABLE)
    return component


for when, (name, night) in enumerate((("Night", 1.0), ("Sunset", 0.6), ("Day", 0.0))):
    if assets.does_asset_exist("/Game/Maps/" + name): # new_level will not overwrite one
        check(assets.delete_asset("/Game/Maps/" + name), "delete old level " + name)
    check(levels.new_level("/Game/Maps/" + name), "new level " + name)
    for group in scene["groups"]:
        mesh = meshes[group["mesh"]]
        if not mesh:
            continue
        actor = spawn(unreal.Actor)
        actor.set_actor_label(scene["meshes"][group["mesh"]]["name"])
        component = add_component(actor, unreal.InstancedStaticMeshComponent)
        component.set_static_mesh(mesh)
        for slot, material in enumerate(group["materials"]):
            index = slot_order[group["mesh"]].get(f"slot{slot}")
            check(index is not None, f"slot{slot} of {scene['meshes'][group['mesh']]['name']}")
            if index is not None:
                component.set_material(index, materials[material])
        component.set_default_custom_primitive_data_float(0, night)
        component.add_instances([transform(p) for p in group["placements"]], False, True)

    # Sun (the moon at night), sky, clouds and the light the sky gives.
    sun = scene["sun"][when]
    towards = unreal.Vector(*sun["to_sun"])
    aim = unreal.MathLibrary.find_look_at_rotation(unreal.Vector(0, 0, 0), towards * -1.0)
    light = movable(spawn(unreal.DirectionalLight, (0, 0, 20000), aim).get_component_by_class(unreal.DirectionalLightComponent))
    # Unreal's atmosphere reddens a low sun itself, so only the moon keeps its own colour.
    peak = max(sun["colour"])
    light.set_intensity(3.14159 * (peak if when == 0 else 3.1))
    colour = [c / peak for c in sun["colour"]] if when == 0 else [1.0, 1.0, 1.0]
    light.set_light_color(unreal.LinearColor(*colour, 1.0))
    light.set_editor_property("atmosphere_sun_light", True)
    spawn(unreal.SkyAtmosphere)
    sky = movable(spawn(unreal.SkyLight).get_component_by_class(unreal.SkyLightComponent))
    sky.set_editor_property("real_time_capture", True)
    clouds = spawn(unreal.VolumetricCloud).get_component_by_class(unreal.VolumetricCloudComponent)
    cloud_material = unreal.load_asset("/Engine/EngineSky/VolumetricClouds/m_SimpleVolumetricCloud_Inst")
    if cloud_material:
        clouds.set_editor_property("material", cloud_material)

    for lamp in scene["lights"]:
        point = movable(spawn(unreal.PointLight, lamp["at"]).get_component_by_class(unreal.PointLightComponent))
        point.set_editor_property("intensity_units", unreal.LightUnits.CANDELAS)
        point.set_intensity(lamp["candela"] * (1.0 if when == 0 else 0.6 if when == 1 else 0.0))
        point.set_attenuation_radius(lamp["radius"])
        point.set_light_color(unreal.LinearColor(*lamp["colour"], 1.0))
        point.set_editor_property("visible", when != 2)

    view = scene["camera"]
    camera = spawn(unreal.CameraActor, view["at"], unreal.Rotator(roll=0, pitch=view["pitch"], yaw=view["yaw"]))
    lens = camera.get_component_by_class(unreal.CameraComponent)
    lens.set_field_of_view(view["fov"])
    lens.set_editor_property("constrain_aspect_ratio", False)
    camera.set_editor_property("auto_activate_for_player", unreal.AutoReceiveInput.PLAYER0)
    check(levels.save_current_level(), "save " + name)
    note(f"level {name} saved")

note(f"done, failures {len(failures)}: {sorted(set(failures))[:20]}")
