"""Unpacks the spike 9 city's surface pictures for the frame speed check.

Usage: python -I spike9_textures.py <spike data folder> <output file>

The engine takes plain texels until M7-04 imports compressed textures. Each of the eleven
surfaces, in the order of spike 9's fetch_assets.py, becomes colour, normal and surface maps of
1024 x 1024 RGBA, one after another. The spike streamed its textures, and at rest held about as
many texels as this. It uses the texconv.exe that spike 9 downloaded, and nothing else.
"""
import json
import pathlib
import subprocess
import sys
import tempfile

data, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
texconv = data / "assets" / "tool" / "texconv.exe"
surfaces = json.loads((data / "assets" / "materials.json").read_text())[:11]
out.parent.mkdir(parents=True, exist_ok=True)
side = 1024
with tempfile.TemporaryDirectory() as made, open(out, "wb") as packed:
    for surface in surfaces:
        for kind in ("colour", "normal", "arm"):
            source = pathlib.Path(surface[kind])
            # The stored numbers are wanted as they are: no gamma is applied either way.
            subprocess.run([texconv, "-nologo", "-y", "--ignore-srgb", "-w", str(side), "-h", str(side),
                            "-m", "1", "-f", "R8G8B8A8_UNORM", "-dx10", "-o", made, source],
                           check=True, capture_output=True)
            picture = (pathlib.Path(made) / (source.stem + ".dds")).read_bytes()
            # A DDS file with the DX10 header: 148 bytes, then the texels.
            texels = picture[148:]
            assert len(texels) == side * side * 4, (source, len(picture))
            packed.write(texels)
print(f"{len(surfaces)} surfaces, {out.stat().st_size} bytes")
