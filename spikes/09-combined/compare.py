# How close each upscaled still comes to the native one. Higher PSNR is closer.
# The baseline is the smaller native picture simply stretched to the large size.
#   python -I compare.py <image dir>
import math
import sys


def load(path):
    with open(path, "rb") as f:
        assert f.readline() == b"P6\n"
        w, h = map(int, f.readline().split())
        f.readline()
        return w, h, f.read()


def psnr(a, b):
    assert len(a) == len(b)
    mse = sum((x - y) * (x - y) for x, y in zip(a, b)) / len(a)
    return 99.0 if mse == 0 else 10 * math.log10(255 * 255 / mse)


def stretch(image, w, h):
    sw, sh, data = image

    def taps(n, sn):
        out = []
        for i in range(n):
            p = min(max((i + 0.5) * sn / n - 0.5, 0.0), sn - 1.0)
            a = min(int(p), sn - 2)
            out.append((a, p - a))
        return out

    xs = taps(w, sw)
    out = bytearray(w * h * 3)
    at = 0
    for y, ty in taps(h, sh):
        top = data[y * sw * 3:(y + 1) * sw * 3]
        bottom = data[(y + 1) * sw * 3:(y + 2) * sw * 3]
        for x, tx in xs:
            j = x * 3
            for c in range(3):
                a = top[j + c] + (top[j + 3 + c] - top[j + c]) * tx
                b = bottom[j + c] + (bottom[j + 3 + c] - bottom[j + c]) * tx
                out[at] = int(a + (b - a) * ty + 0.5)
                at += 1
    return bytes(out)


folder = sys.argv[1]
for when in ("night", "sunset"):
    for target, sources in (("4k", ("1440p", "1080p")), ("1440p", ("1080p",))):
        w, h, native = load(f"{folder}/still-{target}-native-{when}.ppm")
        for source in sources:
            upscaled = load(f"{folder}/still-{target}-from-{source}-{when}.ppm")[2]
            line = f"{when:6} {target:5} from {source}: upscaled {psnr(upscaled, native):.1f} dB"
            small = f"{folder}/still-{source}-native-{when}.ppm"
            try:
                line += f", stretched {psnr(stretch(load(small), w, h), native):.1f} dB"
            except FileNotFoundError:
                pass
            print(line, flush=True)
