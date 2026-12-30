"""Draws icon.png, icon.ico and icon.icns: a via that joins a red top track to a blue bottom track."""
import math, os, struct, zlib

RED, BLUE, GOLD, HOLE = (240, 82, 70), (70, 138, 246), (246, 190, 82), (15, 20, 28)


def segment(x, y, a, b):
    dx, dy = b[0] - a[0], b[1] - a[1]
    t = max(0, min(1, ((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy)))
    return math.hypot(x - a[0] - t * dx, y - a[1] - t * dy)


def track(x, y, pts):
    return min(segment(x, y, a, b) for a, b in zip(pts, pts[1:]))


def pixels(n, margin=1.0):
    """`margin` above 1 draws it smaller: icons on a Mac leave room around them."""
    small = n <= 32
    wide, ring, hole = (23, 70, 29) if small else (17, 58, 25)
    px = 256 / n
    rows = []
    for j in range(n):
        row = bytearray([0])
        for i in range(n):
            x, y = (128 + ((k + 0.5) * px - 128) * margin for k in (i, j))
            cover = lambda d: max(0.0, min(1.0, 0.5 - d / px / margin))
            q = [max(abs(v - 128) - 124 + 54, 0) for v in (x, y)]
            alpha = cover(math.hypot(*q) - 54)
            t = y / 256
            c = [34 - 14 * t, 46 - 20 * t, 62 - 26 * t]

            def put(color, d, a=1.0):
                k = cover(d) * a
                for m in range(3):
                    c[m] += (color[m] - c[m]) * k

            if not small:
                # Neighbouring tracks, further away.
                put(BLUE, track(x, y, [(128, 270), (128, 214), (42, 128), (-10, 128)]) - 7, 0.38)
                put(RED, track(x, y, [(128, -10), (128, 42), (214, 128), (270, 128)]) - 7, 0.38)
            put(BLUE, track(x, y, [(128, 128), (190, 190), (190, 270)]) - wide)
            put(RED, track(x, y, [(128, 128), (66, 66), (66, -10)]) - wide)
            r = math.hypot(x - 128, y - 128)
            put((24, 32, 44), r - ring - (0 if small else 9))
            put(BLUE, track(x, y, [(128, 128), (190, 190)]) - wide)
            put(RED, track(x, y, [(128, 128), (66, 66)]) - wide)
            put(GOLD, r - ring)
            put(HOLE, r - hole)
            row += bytes(round(v) for v in c) + bytes([round(alpha * 255)])
        rows.append(bytes(row))
    return b"".join(rows)


def png(n, margin=1.0):
    chunk = lambda k, d: struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))
    head = struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(pixels(n, margin), 9)) + chunk(b"IEND", b"")


here = os.path.dirname(os.path.abspath(__file__))
sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
images = [png(n) for n in sizes]
at, table = 6 + 16 * len(sizes), b""
for n, d in zip(sizes, images):
    table += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(d), at)
    at += len(d)
open(os.path.join(here, "icon.ico"), "wb").write(struct.pack("<HHH", 0, 1, len(sizes)) + table + b"".join(images))
open(os.path.join(here, "icon.png"), "wb").write(images[-1])

# The square takes 824 of 1024 pixels on a Mac. Several kinds hold the same size: for a screen
# with that many points, and for a sharper one with half as many.
mac = {n: png(n, 248 / 256 * 1024 / 824) for n in (16, 32, 64, 128, 256, 512, 1024)}
kinds = [("icp4", 16), ("icp5", 32), ("ic11", 32), ("ic12", 64), ("ic07", 128), ("ic13", 256), ("ic08", 256), ("ic14", 512), ("ic09", 512), ("ic10", 1024)]
body = b"".join(k.encode() + struct.pack(">I", len(mac[n]) + 8) + mac[n] for k, n in kinds)
open(os.path.join(here, "icon.icns"), "wb").write(b"icns" + struct.pack(">I", len(body) + 8) + body)
