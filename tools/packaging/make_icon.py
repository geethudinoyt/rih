import struct, zlib, math

W = H = 128
rows = []
for y in range(H):
    row = bytearray([0])
    for x in range(W):
        # rounded square mask
        r = 28
        cx = min(max(x, r), W - 1 - r)
        cy = min(max(y, r), H - 1 - r)
        inside = (x - cx) ** 2 + (y - cy) ** 2 <= r * r
        if inside:
            # vertical gradient violet -> cyan
            t = y / (H - 1)
            cr = int(0x7C * (1 - t) + 0x22 * t)
            cg = int(0x5C * (1 - t) + 0xD3 * t)
            cb = int(0xFF * (1 - t) + 0xEE * t)
            # white ring (an "O") in the middle
            d = math.hypot(x - 64, y - 64)
            if 22 <= d <= 34:
                cr = cg = cb = 255
            if 10 <= d < 22:
                cr = int(0x7C * (1 - t) + 0x22 * t)
                cg = int(0x5C * (1 - t) + 0xD3 * t)
                cb = int(0xFF * (1 - t) + 0xEE * t)
            row += bytes([cr, cg, cb, 255])
        else:
            row += bytes([0, 0, 0, 0])
    rows.append(bytes(row))

raw = b"".join(rows)

def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

png = b"\x89PNG\r\n\x1a\n"
png += chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, 8, 6, 0, 0, 0))
png += chunk(b"IDAT", zlib.compress(raw, 9))
png += chunk(b"IEND", b"")
open("tools/packaging/rih.png", "wb").write(png)
print("wrote tools/packaging/rih.png", len(png))
