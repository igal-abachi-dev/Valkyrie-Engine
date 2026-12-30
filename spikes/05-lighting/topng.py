"""PPM (P6) to PNG, halving the size so the pictures are easy to look at.
Usage: python -I topng.py <in.ppm> <out.png> [shrink]"""
import struct, sys, zlib

with open(sys.argv[1], "rb") as f:
    assert f.readline() == b"P6\n"
    w, h = map(int, f.readline().split())
    f.readline()
    data = f.read()
step = int(sys.argv[3]) if len(sys.argv) > 3 else 2
rows = []
for y in range(0, h - step + 1, step):
    row = bytearray([0])
    for x in range(0, w - step + 1, step):
        for c in range(3):
            row.append(sum(data[((y + j) * w + x + i) * 3 + c] for j in range(step) for i in range(step)) // (step * step))
    rows.append(bytes(row))


def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))


with open(sys.argv[2], "wb") as f:
    f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">2I5B", w // step, h // step, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(b"".join(rows), 6)) + chunk(b"IEND", b""))
