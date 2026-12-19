#!/usr/bin/env python3
"""Makes scripts/windows/pi-pocket-desktop.ico from assets/pi-pocket-desktop.svg (WIN-ICON).

16 to 128 px as 32-bit bitmaps (Windows and Rune's set_app_icon_resource load these), 256 px as a
PNG. Needs rsvg-convert and ImageMagick (magick). Run it from the repository root after a change
of the SVG, and commit the .ico: the build and the installer use the committed file.
"""
import struct
import subprocess

SVG = "assets/pi-pocket-desktop.svg"
OUT = "scripts/windows/pi-pocket-desktop.ico"
BITMAP_SIZES = [16, 20, 24, 32, 40, 48, 64, 128]


def png(size):
    return subprocess.run(
        ["rsvg-convert", "-w", str(size), "-h", str(size), SVG],
        check=True, capture_output=True).stdout


def bitmap(size):
    rgba = subprocess.run(["magick", "png:-", "-depth", "8", "rgba:-"],
                          input=png(size), check=True, capture_output=True).stdout
    assert len(rgba) == size * size * 4
    header = struct.pack("<IiiHHIIiiII", 40, size, 2 * size, 1, 32, 0, 0, 0, 0, 0, 0)
    rows = []
    for y in range(size - 1, -1, -1):
        row = bytearray()
        for x in range(size):
            r, g, b, a = rgba[(y * size + x) * 4:(y * size + x) * 4 + 4]
            row += bytes((b, g, r, a))
        rows.append(bytes(row))
    mask = b"\0" * (((size + 31) // 32) * 4 * size)
    return header + b"".join(rows) + mask


images = [(s, bitmap(s)) for s in BITMAP_SIZES] + [(256, png(256))]
head = struct.pack("<HHH", 0, 1, len(images))
offset = 6 + 16 * len(images)
body = b""
for size, data in images:
    head += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset + len(body))
    body += data
with open(OUT, "wb") as f:
    f.write(head + body)
