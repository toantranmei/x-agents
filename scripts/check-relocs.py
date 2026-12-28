"""Fail when a Windows program carries broken base relocations. Usage: check-relocs.py <file.exe>...

GNU ld sometimes emits a relocation for a field that is not an address. Wine loads programs at their preferred address and
never notices. Windows moves them, which rewrites that field and crashes the program.
"""
import struct, sys


def bad(path):
    d = open(path, "rb").read()
    pe = struct.unpack_from("<I", d, 0x3C)[0]
    count, optional = struct.unpack_from("<H", d, pe + 6)[0], struct.unpack_from("<H", d, pe + 20)[0]
    head = pe + 24
    base, size = struct.unpack_from("<Q", d, head + 24)[0], struct.unpack_from("<I", d, head + 56)[0]
    parts = [struct.unpack_from("<IIII", d, head + optional + 40 * i + 8) for i in range(count)]

    def at(rva):
        for _, start, raw, offset in parts:
            if start <= rva < start + raw:
                return offset + rva - start
        return None

    rva, long = struct.unpack_from("<II", d, head + 112 + 5 * 8)
    found, total, p = [], 0, at(rva)
    end = p + long
    while p < end:
        page, block = struct.unpack_from("<II", d, p)
        if block < 8:
            break
        for i in range((block - 8) // 2):
            kind, spot = divmod(struct.unpack_from("<H", d, p + 8 + 2 * i)[0], 4096)
            if kind == 0:
                continue
            if kind != 10:
                # Only whole 64-bit addresses may move in a 64-bit program.
                found.append(page + spot)
                continue
            total += 1
            where = at(page + spot)
            value = struct.unpack_from("<Q", d, where)[0] if where is not None else None
            if value is None or not base <= value <= base + size:
                found.append(page + spot)
        p += block
    return found, total


failed = False
for path in sys.argv[1:]:
    found, total = bad(path)
    failed |= bool(found)
    print(f"{path}: {total} relocations, {len(found)} broken", *(hex(f) for f in found[:8]))
sys.exit(failed)
