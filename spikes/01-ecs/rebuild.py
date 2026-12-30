"""Time a small real edit: change one literal in a system, rebuild, restore."""
import subprocess, sys, time, pathlib, os

here = pathlib.Path(__file__).resolve().parent
clang, target = sys.argv[1], sys.argv[2]

def timed(cmd, cwd):
    t = time.perf_counter()
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if r.returncode:
        sys.exit(r.stderr[-3000:])
    return time.perf_counter() - t

def measure(label, file, old, new, cmd, cwd):
    original = file.read_text()
    assert original.count(old) == 1, (file, old)
    timed(cmd, cwd)  # make sure everything else is built
    times = []
    try:
        for i in range(4):
            file.write_text(original.replace(old, new) if i % 2 == 0 else original)
            times.append(timed(cmd, cwd))
    finally:
        file.write_text(original)
    print(f"{label:28} median {sorted(times)[len(times)//2]:6.2f}s  worst {max(times):6.2f}s", flush=True)

for profile in ["dev", "release"]:
    flags = ["--release"] if profile == "release" else []
    for v in ["own-core", "bevy-lean", "bevy-full"]:
        file = here / "own-core/src/main.rs" if v == "own-core" else here / "shared/bevy_sim.rs"
        measure(f"rust {v} {profile}", file, "h.0 -= 1.0", "h.0 -= 1.5",
                ["cargo", "build", *flags, "--target-dir", f"{target}-{v}"], here / v)
    opt = ["-O2", "-DNDEBUG"] if profile == "release" else ["-O1", "-g"]
    measure(f"c++ own-core {profile}", here / "own-core-cpp/main.cpp", "hp[i] -= 1.0f", "hp[i] -= 1.5f",
            [clang, "-std=c++23", *opt, "-fuse-ld=lld", "-D_CRT_SECURE_NO_WARNINGS", "main.cpp",
             "-o", f"{target}-cpp/rebuild-{profile}.exe"], here / "own-core-cpp")
