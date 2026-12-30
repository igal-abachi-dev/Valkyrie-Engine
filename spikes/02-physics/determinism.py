"""Run every engine on Windows and Linux (WSL), 1 and 16 threads, and compare
the state hash of every tick."""
import os, subprocess, sys, pathlib
from concurrent.futures import ThreadPoolExecutor

base = pathlib.Path(os.environ["LOCALAPPDATA"]) / "valkyrie-spikes"
win = base / "target/s2/release/physics.exe"
lin = base / "target/s2-linux/x86_64-unknown-linux-gnu/release/physics"
out = base / "det"
out.mkdir(exist_ok=True)
TICKS = 36000

def wsl_path(p):
    p = str(p).replace("\\", "/")
    return f"/mnt/{p[0].lower()}{p[2:]}"

def run(job):
    engine, tuned, os_name, threads = job
    label = f"{engine}{'-tuned' if tuned else ''}-{os_name}-{threads}t"
    path = out / f"{label}.hashes"
    args = ["run", "--engine", engine, "--threads", str(threads), "--ticks", str(TICKS)]
    env = dict(os.environ)
    if os_name == "windows":
        if tuned:
            env["JOLT_TUNED"] = "1"
        cmd = [str(win), *args, "--out", str(path)]
    else:
        prefix = ["env", "JOLT_TUNED=1"] if tuned else []
        cmd = ["wsl", "-d", "openSUSE-Leap-16.0", "--", *prefix, wsl_path(lin), *args, "--out", wsl_path(path)]
    r = subprocess.run(cmd, capture_output=True, text=True, env=env)
    print(label, (r.stdout.strip() or r.stderr.strip()[-400:]), flush=True)

jobs = [(e, t, o, n)
        for e, t in [("box3d", False), ("jolt", False), ("rapier", False), ("jolt", True)]
        for n in [16, 1] for o in ["windows", "linux"]]
with ThreadPoolExecutor(6) as pool:
    list(pool.map(run, jobs))

print("--- per-tick comparison against windows 1 thread")
for engine in ["jolt", "jolt-tuned", "box3d", "rapier"]:
    ref = (out / f"{engine}-windows-1t.hashes").read_bytes()
    for other in ["windows-16t", "linux-1t", "linux-16t"]:
        h = (out / f"{engine}-{other}.hashes").read_bytes()
        first = next((i // 8 for i in range(0, min(len(h), len(ref)), 8) if h[i:i + 8] != ref[i:i + 8]), None)
        same = first is None and len(h) == len(ref) == TICKS * 8
        print(f"{engine:11} {other:12} ticks={len(h) // 8} identical={same} first_divergence_tick={first}")
