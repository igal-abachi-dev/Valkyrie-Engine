# Frame times from an Unreal CSV profile, leaving out the first frames (loading, shaders).
#   python -I summarize.py <file.csv> [frames to skip]
import csv
import sys

csv.field_size_limit(1 << 30)  # Unreal writes one very long metadata line
with open(sys.argv[1], newline="", encoding="utf-8", errors="replace") as f:
    rows = list(csv.reader(f))
header = rows[0]
# Unreal repeats the header and adds a metadata line at the end of the file.
frames = [r for r in rows[1:] if len(r) >= len(header) - 1 and r[: 1] != header[: 1]]
skip = int(sys.argv[2]) if len(sys.argv) > 2 else 600


def column(name):
    if name not in header:
        return None
    at = header.index(name)
    values = []
    for r in frames[skip:]:
        try:
            values.append(float(r[at]))
        except (ValueError, IndexError):
            pass
    return sorted(values)


for name in ("GPUTime", "FrameTime", "GameThreadTime", "RenderThreadTime"):
    v = column(name)
    if v:
        p = lambda q: v[int((len(v) - 1) * q)]
        print(f"{name:18} frames={len(v)} p50={p(0.5):.2f} p99={p(0.99):.2f} over16.6={sum(x > 16.6 for x in v)}")
