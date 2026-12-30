"""Spike 7b: two agents edit one scene. Which text formats merge cleanly and
correctly with plain git, what does a field-level merge add, and what does a
revision-checked patch protocol cost?"""
import copy, json, pathlib, random, re, subprocess, tempfile, threading, time

FIELDS = ["name", "Transform.pos", "Transform.rot", "Transform.scale", "Mesh.asset", "Body.mass"]
EXTRA = ["Light.lumens", "Script.module", "Audio.clip"]
TRIALS = 100


def value(r, f):
    if f.startswith("Transform"):
        return [round(r.uniform(-100, 100), 3) for _ in range(4 if f.endswith("rot") else 3)]
    if f in ("Body.mass", "Light.lumens"):
        return round(r.uniform(1, 5000), 2)
    return f"asset_{r.randrange(10**6)}"


def new_id(r):
    return f"{r.getrandbits(64):016x}"


def make_scene(r, n=40):
    return {new_id(r): {f: value(r, f) for f in FIELDS} for _ in range(n)}


# ---- formats: write(scene) keeps insertion (creation) order unless stated ----
def j(v):
    return json.dumps(v)


def json_array(s):
    return json.dumps({"entities": [{"id": i, **c} for i, c in s.items()]}, indent=2) + "\n"


def json_map_sorted(s):
    return json.dumps(s, indent=2, sort_keys=True) + "\n"


def ron_nested(s):
    out = ["Scene(entities: ["]
    for i, c in s.items():
        out.append(f'    (id: "{i}", components: {{')
        groups = {}
        for f, v in c.items():
            comp, _, field = f.partition(".")
            groups.setdefault(comp, []).append((field or "value", v))
        for comp, kv in groups.items():
            out.append(f"        {comp}: (")
            out += [f"            {k}: {j(v)}," for k, v in kv]
            out.append("        ),")
        out.append("    }),")
    return "\n".join(out + ["])"]) + "\n"


def valk_blocks(s):
    out = []
    for i in sorted(s):
        out.append(f"entity {i}")
        out += [f"  {f} = {j(s[i][f])}" for f in sorted(s[i])]
        out.append("")
    return "\n".join(out) + "\n"


def valk_spaced(s):
    """One field per line, sorted, with a blank line after every field."""
    out = []
    for i in sorted(s):
        out += [f"entity {i}", ""]
        for f in sorted(s[i]):
            out += [f"  {f} = {j(s[i][f])}", ""]
    return "\n".join(out) + "\n"


def parse_json_array(t):
    return {e.pop("id"): e for e in json.loads(t)["entities"]}


def parse_ron(t):
    scene, ent, comp = {}, None, None
    for line in t.splitlines():
        if m := re.match(r'\s*\(id: "(\w+)"', line):
            assert m[1] not in scene, "duplicate id"
            ent = scene[m[1]] = {}
        elif m := re.match(r"        (\w+): \($", line):
            comp = m[1]
        elif m := re.match(r"            (\w+): (.*),$", line):
            key = comp if m[1] == "value" else f"{comp}.{m[1]}"
            assert key not in ent, "duplicate field"
            ent[key] = json.loads(m[2])
    return scene


def parse_valk(t):
    scene, ent = {}, None
    for line in t.splitlines():
        if line.startswith("entity "):
            assert line[7:] not in scene, "duplicate id"
            ent = scene[line[7:]] = {}
        elif line.strip():
            k, v = line.strip().split(" = ", 1)
            assert k not in ent, "duplicate field"
            ent[k] = json.loads(v)
    return scene


def no_dupes(pairs):
    keys = [k for k, _ in pairs]
    assert len(keys) == len(set(keys)), "duplicate key"
    return dict(pairs)


FORMATS = {
    "json array": (json_array, parse_json_array),
    "json map, sorted": (json_map_sorted, lambda t: json.loads(t, object_pairs_hook=no_dupes)),
    "ron nested": (ron_nested, parse_ron),
    "valk blocks, sorted": (valk_blocks, parse_valk),
    "valk spaced, sorted": (valk_spaced, parse_valk),
}


# ---- field-level three-way merge ----
def merge_semantic(base, ours, theirs):
    """Returns (merged, conflicts)."""
    out, conflicts = {}, []
    for i in list(base) + [i for i in ours if i not in base] + [i for i in theirs if i not in base and i not in ours]:
        b, o, t = base.get(i), ours.get(i), theirs.get(i)
        if o == t:
            merged = o
        elif o == b:
            merged = t
        elif t == b:
            merged = o
        elif o is None or t is None:
            conflicts.append((i, "deleted and edited"))
            merged = o or t
        else:
            merged = {}
            for f in set(o) | set(t):
                bv, ov, tv = (b or {}).get(f), o.get(f), t.get(f)
                if ov != tv and ov != bv and tv != bv:
                    conflicts.append((i, f))
                v = tv if ov == bv else ov
                if v is not None:
                    merged[f] = v
        if merged is not None:
            out[i] = merged
    return out, conflicts


# ---- scenarios: each mutates two copies of a base scene ----
def two_ids(r, s, adjacent):
    ids = sorted(s)
    if adjacent:
        k = r.randrange(len(ids) - 1)
        return ids[k], ids[k + 1]
    a, b = r.sample(ids, 2)
    return a, b


def edit(r, s, i, f):
    s[i][f] = value(r, f)


def sc_same_entity(r, a, b):
    i = r.choice(list(a))
    f, g = r.sample(FIELDS, 2)
    edit(r, a, i, f), edit(r, b, i, g)


def sc_neighbours(r, a, b):
    i, k = two_ids(r, a, True)
    edit(r, a, i, r.choice(FIELDS)), edit(r, b, k, r.choice(FIELDS))


def sc_far(r, a, b):
    i, k = two_ids(r, a, False)
    edit(r, a, i, r.choice(FIELDS)), edit(r, b, k, r.choice(FIELDS))


def sc_both_add(r, a, b):
    for s in (a, b):
        s[new_id(r)] = {f: value(r, f) for f in FIELDS}


def sc_add_components(r, a, b):
    i = r.choice(list(a))
    f, g = r.sample(EXTRA, 2)
    edit(r, a, i, f), edit(r, b, i, g)


def sc_delete_other(r, a, b):
    i, k = two_ids(r, a, r.random() < 0.5)
    del a[i]
    edit(r, b, k, r.choice(FIELDS))


def sc_delete_same(r, a, b):
    i = r.choice(list(a))
    del a[i]
    edit(r, b, i, r.choice(FIELDS))


def sc_same_field(r, a, b):
    i, f = r.choice(list(a)), r.choice(FIELDS)
    edit(r, a, i, f), edit(r, b, i, f)


SCENARIOS = [sc_same_entity, sc_neighbours, sc_far, sc_both_add, sc_add_components, sc_delete_other,
             sc_delete_same, sc_same_field]


def git_merge(dir, base, ours, theirs):
    paths = [dir / n for n in ("ours", "base", "theirs")]
    for p, text in zip(paths, (ours, base, theirs)):
        p.write_bytes(text.encode())
    r = subprocess.run(["git", "merge-file", "-p", *map(str, paths)], capture_output=True)
    return r.returncode, r.stdout.decode()


def merge_table():
    print(f"== git merge-file, {TRIALS} random scenes per scenario, {len(SCENARIOS)} scenarios")
    print("ok = correct result or a correct conflict; false = conflict that should have merged;")
    print("WRONG = merged cleanly into a wrong or unreadable scene")
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        for name, (write, parse) in FORMATS.items():
            cells, totals = [], [0, 0, 0]
            for sc in SCENARIOS:
                r = random.Random(sc.__name__)
                ok = false = wrong = 0
                for _ in range(TRIALS):
                    base = make_scene(r)
                    a, b = copy.deepcopy(base), copy.deepcopy(base)
                    sc(r, a, b)
                    expected, conflicts = merge_semantic(base, a, b)
                    code, text = git_merge(d, write(base), write(a), write(b))
                    if code > 0:
                        ok, false = ok + bool(conflicts), false + (not conflicts)
                        continue
                    try:
                        good = not conflicts and parse(text) == expected
                    except Exception:
                        good = False
                    ok, wrong = ok + good, wrong + (not good)
                cells.append(f"{sc.__name__[3:]}={ok}/{false}/{wrong}")
                totals = [t + v for t, v in zip(totals, (ok, false, wrong))]
            print(f"{name:20} ok={totals[0]} false={totals[1]} WRONG={totals[2]}  (ok/false/WRONG) " + " ".join(cells))

    r = random.Random(1)
    ok = 0
    for sc in SCENARIOS:
        for _ in range(TRIALS):
            base = make_scene(r)
            a, b = copy.deepcopy(base), copy.deepcopy(base)
            sc(r, a, b)
            merged, conflicts = merge_semantic(base, parse_valk(valk_blocks(a)), parse_valk(valk_blocks(b)))
            expect_conflict = sc in (sc_delete_same, sc_same_field)
            ok += bool(conflicts) == expect_conflict
    print(f"field-level merge driver: conflicts reported exactly when expected in {ok}/{TRIALS * len(SCENARIOS)}")


# ---- live editing: patches with expect_revision ----
def patch_protocol(scope, agents=2, edits=300):
    r = random.Random(7)
    scene = make_scene(r)
    ids = list(scene)
    revs, scene_rev, lock = {}, [0], threading.Lock()
    rejected, applied = [0], []

    def key(i, f):
        return {"scene": None, "entity": i, "field": (i, f)}[scope]

    def agent(n):
        rr = random.Random(n)
        for k in range(edits):
            i, f, token = rr.choice(ids), rr.choice(FIELDS), f"agent{n}-{k}"
            while True:
                with lock:
                    seen = revs.get(key(i, f), 0)
                time.sleep(rr.uniform(0.0005, 0.002))  # the agent "thinks"
                with lock:
                    if revs.get(key(i, f), 0) == seen:
                        scene[i][f] = token
                        scene_rev[0] += 1
                        revs[key(i, f)] = scene_rev[0]
                        applied.append((i, f, token))
                        break
                    rejected[0] += 1

    threads = [threading.Thread(target=agent, args=(n,)) for n in range(agents)]
    [t.start() for t in threads]
    [t.join() for t in threads]
    final = {(i, f): tok for i, f, tok in applied}
    lost = sum(scene[i][f] != tok for (i, f), tok in final.items())
    print(f"revision per {scope:7} agents={agents} applied={len(applied)} rejected_then_retried={rejected[0]} lost_updates={lost}")


if __name__ == "__main__":
    merge_table()
    print("== live patches")
    for agents in (2, 8):
        for scope in ("scene", "entity", "field"):
            patch_protocol(scope, agents)
