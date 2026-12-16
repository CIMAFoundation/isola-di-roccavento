"""Bake 8 azimuths x 4 elevations of each scan. Run with numpy, Pillow and cc."""
import ctypes
from argparse import ArgumentParser
import json
from pathlib import Path
import subprocess
import tempfile

import numpy as np
from PIL import Image

parser = ArgumentParser(description=__doc__)
parser.add_argument("--lite", action="store_true", help="Bake the smaller phone atlas")
lite = parser.parse_args().lite
side = 64 if lite else 96
stride = side * 2
root = Path(__file__).resolve().parents[2] / "assets/models"
index = json.loads((root / "vegetation_scans.json").read_text())
assert index["vertex_bytes"] == 36
cards = np.array(Image.open(root / "foliage_scans.png").convert("RGBA"))
assert cards.shape == (4096, 4096, 4)
data = np.fromfile(root / "vegetation_scans.bin", dtype=np.uint8)
output = np.zeros((len(index["plants"]) * stride, 32 * side, 4), dtype=np.uint8)
with tempfile.TemporaryDirectory() as tmp:
    lib = Path(tmp) / "views.so"
    subprocess.run(["cc", f"-DSIDE={side}", "-O3", "-shared", "-fPIC", str(Path(__file__).with_name("views.c")), "-lm", "-o", lib], check=True)
    bake = ctypes.CDLL(str(lib)).bake
    bake.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p]
    bake.restype = None
    for row, name in enumerate(sorted(index["plants"])):
        level = index["plants"][name]["lod1"]
        bake(data.ctypes.data + level["offset"], level["vertices"], level["indices"], cards.ctypes.data, output[row * stride].ctypes.data)
        for tile in np.split(output[row * stride:row * stride + side, :, 3], 32, axis=1):
            assert tile.max() == 255 and not tile[[0, -1]].any() and not tile[:, [0, -1]].any(), name
Image.fromarray(output).save(root / ("foliage_views_lite.png" if lite else "foliage_views.png"))
