"""Streamed v5 provisioning, offline copy and validation. Never open a live disk."""
import fcntl
import os
from pathlib import Path
import struct

PAYLOAD = 3584
INODES = 18
MAX_BLOCKS = 1048576


def revision(info):
    # Reading can change atime; only content/identity metadata detects concurrent changes.
    return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns, info.st_mode


def checksum(data):
    value = 0xcbf29ce484222325
    for byte in data:
        value = ((value ^ byte) * 0x100000001b3) & ((1 << 64) - 1)
    return value


def seal(data):
    struct.pack_into("<Q", data, 504, checksum(data[:504]))
    return data


def read_sector(image, sector):
    image.seek(sector * 512)
    data = image.read(512)
    if len(data) != 512:
        raise ValueError("truncated sector")
    return data


def write_sector(image, sector, data):
    assert len(data) == 512
    image.seek(sector * 512)
    image.write(data)


def layout(size, nodes):
    if size % 512 or not 1024 * 1024 <= size <= 0xffffffff * 512:
        raise ValueError("size must be sector-aligned and at least 1MiB")
    if not 64 <= nodes <= 65536:
        raise ValueError("inode quota must be in 64..65536")
    sectors = size // 512
    bitmap = INODES + nodes
    low, high = 0, max(0, (sectors - bitmap) // 8)
    while low < high:
        middle = (low + high + 1) // 2
        start = ((bitmap + (middle + 4095) // 4096 + 7) // 8) * 8
        if start + middle * 8 <= sectors:
            low = middle
        else:
            high = middle - 1
    blocks = low
    data = ((bitmap + (blocks + 4095) // 4096 + 7) // 8) * 8
    if not 1 <= blocks <= MAX_BLOCKS:
        raise ValueError("data block quota must be in 1..1048576; reduce disk size or inode quota")
    return sectors, bitmap, data, blocks


def header(size, nodes, generation=1):
    sectors, bitmap, data, blocks = layout(size, nodes)
    b = bytearray(512)
    b[:8] = b"MINIKFS\0"
    struct.pack_into("<6I", b, 8, 5, 512, sectors, nodes, PAYLOAD, 1)
    struct.pack_into("<3QI", b, 32, generation, bitmap, data, blocks)
    return seal(b)


def record(kind, parent, name, length=0, head=0, tail=0, uid=0, gid=0, mode=0o755):
    b = bytearray(512)
    struct.pack_into("<BB2xIQ5I", b, 0, kind, len(name), parent, length, head, tail, uid, gid, mode)
    b[40:40+len(name)] = name
    return seal(b)


def provision(path, size=64 * 1024 * 1024, nodes=128):
    h = header(size, nodes)
    with Path(path).open("xb") as image:
        image.truncate(size)
        write_sector(image, 0, h)
        write_sector(image, INODES, record(2, 0, b""))
        image.flush()
        os.fsync(image.fileno())


def validate(image):
    """Bounded host bitmap plus streamed records/blocks; never buffer file contents."""
    h = read_sector(image, 0)
    size = os.fstat(image.fileno()).st_size
    nodes = struct.unpack_from("<I", h, 20)[0]
    sectors, bitmap, data, blocks = layout(size, nodes)
    generation = struct.unpack_from("<Q", h, 32)[0]
    if h != header(size, nodes, generation) or not 0 < generation < (1 << 64) - 1:
        raise ValueError("invalid v5 superblock")
    if any(read_sector(image, 1)):
        raise ValueError("pending v5 recovery; boot/recover a private copy before conversion")
    allocated = bytearray((blocks + 7) // 8)
    image.seek(bitmap * 512)
    disk_bitmap = image.read(((blocks + 4095) // 4096) * 512)
    records = {}
    siblings = set()
    for index in range(nodes):
        b = read_sector(image, INODES + index)
        if b[0] == 0:
            if index == 0 or any(b):
                raise ValueError("invalid unused inode")
            continue
        kind, name_length, orphan = b[:3]
        parent, length, head, tail, uid, gid, mode = struct.unpack_from("<IQ5I", b, 4)
        name = b[40:40+name_length]
        name.decode("utf-8", errors="strict")
        if (kind not in (1, 2) or name_length >= 48 or orphan not in (0, 1) or b[3]
                or parent >= nodes or length > blocks * PAYLOAD or mode & ~0o777
                or any(b[36:40]) or any(b[40+name_length:504])
                or struct.unpack_from("<Q", b, 504)[0] != checksum(b[:504])
                or (kind == 2 and (length or head or tail or orphan))
                or (not length and (head or tail))):
            raise ValueError("invalid v5 inode")
        if index == 0:
            if kind != 2 or parent or name or orphan:
                raise ValueError("invalid root")
        elif not name or name in (b".", b"..") or b"/" in name or b"\0" in name:
            raise ValueError("invalid inode name")
        if not orphan and index:
            sibling = (parent, name)
            if sibling in siblings:
                raise ValueError("duplicate sibling")
            siblings.add(sibling)
        records[index] = (kind, parent, name, length, uid, gid, mode, orphan)
        id_ = head
        count = (length + PAYLOAD - 1) // PAYLOAD
        for ordinal in range(count):
            if not 1 <= id_ <= blocks:
                raise ValueError("extent outside volume")
            mask = 1 << ((id_ - 1) % 8)
            position = (id_ - 1) // 8
            if allocated[position] & mask or not disk_bitmap[position] & mask:
                raise ValueError("overlapping/cyclic/unallocated extent")
            allocated[position] |= mask
            e = read_sector(image, data + (id_ - 1) * 8)
            next_, owner, stored_ordinal = struct.unpack_from("<3I", e, 8)
            contents = image.read(PAYLOAD)
            if (len(contents) != PAYLOAD or e[:8] != b"MINIKB05" or owner != index
                    or stored_ordinal != ordinal or next_ > blocks or any(e[20:24])
                    or any(e[32:504]) or struct.unpack_from("<Q", e, 504)[0] != checksum(e[:504])
                    or struct.unpack_from("<Q", e, 24)[0] != checksum(contents)):
                raise ValueError("invalid extent header/data checksum")
            if ordinal + 1 == count:
                if next_ or id_ != tail or any(contents[length - ordinal * PAYLOAD:]):
                    raise ValueError("invalid extent tail/uninitialized bytes")
            id_ = next_
    if disk_bitmap != allocated + bytes(len(disk_bitmap) - len(allocated)):
        raise ValueError("leaked allocation or nonzero bitmap padding")
    for index, n in records.items():
        if n[7]:
            continue
        current = index
        size = 5
        seen = set()
        while current:
            if current in seen or current not in records:
                raise ValueError("cyclic/absent ancestor")
            seen.add(current)
            child = records[current]
            parent = records.get(child[1])
            if parent is None or parent[0] != 2 or parent[7]:
                raise ValueError("invalid parent")
            size += len(child[2]) + 1
            if size > 128:
                raise ValueError("path exceeds ABI bound")
            current = child[1]
    return records


def convert(source, output, legacy, additions=(), size=64 * 1024 * 1024, nodes=128):
    """Source must be stopped. Advisory lock plus stat guard reject concurrent writers."""
    source, output = Path(source), Path(output)
    if source.is_symlink() or not source.is_file():
        raise ValueError("source must be a stopped regular file, not a device/symlink")
    with source.open("rb") as old:
        fcntl.lockf(old, fcntl.LOCK_SH | fcntl.LOCK_NB)
        before = os.fstat(old.fileno())
        if before.st_size > legacy["RECOVERY_BYTES"]:
            raise ValueError("legacy source has unexpected trailing capacity")
        original = old.read()
        old_nodes = legacy["validate_image"](original)
        version = struct.unpack_from("<I", original, 8)[0]
        generation = struct.unpack_from("<Q", original, 32)[0] + 1
        if generation >= (1 << 64) - 1:
            raise ValueError("generation exhausted")
        h = header(size, nodes, generation)
        _, bitmap, data, blocks = layout(size, nodes)
        allocated = bytearray(((blocks + 4095) // 4096) * 512)
        next_block = 1
        installed = {}

        def install(image, index, kind, parent, name, length, reader, uid, gid, mode):
            nonlocal next_block
            count = (length + PAYLOAD - 1) // PAYLOAD
            if next_block + count - 1 > blocks:
                raise ValueError("output data capacity exhausted")
            head = next_block if count else 0
            for ordinal in range(count):
                id_ = next_block
                next_block += 1
                chunk = reader(min(PAYLOAD, length - ordinal * PAYLOAD))
                if len(chunk) != min(PAYLOAD, length - ordinal * PAYLOAD):
                    raise ValueError("source shortened during conversion")
                contents = chunk + bytes(PAYLOAD - len(chunk))
                e = bytearray(512)
                e[:8] = b"MINIKB05"
                struct.pack_into("<3I", e, 8, id_ + 1 if ordinal + 1 < count else 0, index, ordinal)
                struct.pack_into("<Q", e, 24, checksum(contents))
                write_sector(image, data + (id_ - 1) * 8, seal(e))
                image.write(contents)
                allocated[(id_ - 1) // 8] |= 1 << ((id_ - 1) % 8)
            write_sector(image, INODES + index, record(kind, parent, name, length,
                         head, next_block - 1 if count else 0, uid, gid, mode))
            installed[index] = (kind, parent, name)

        # Validate the entire source before the exclusive output is created.
        with output.open("x+b") as image:
            try:
                image.truncate(size)
                write_sector(image, 0, h)
                for index, n in enumerate(old_nodes):
                    if n is None:
                        continue
                    kind, parent, name = n[:3]
                    length = struct.unpack_from("<I", original, 512 + index * 64 + 4)[0]
                    if version >= 2:
                        uid, gid, mode = struct.unpack_from("<3I", original, legacy["DATA"] + index * 16)
                    else:
                        uid, gid, mode = 0, 0, 0o755 if kind == 2 else 0o644
                    old.seek((legacy["METADATA"] if version >= 3 else legacy["DATA"])
                             + index * (legacy["LARGE_CAPACITY"] if version >= 3 else legacy["CAPACITY"]))
                    install(image, index, kind, parent, name, length, old.read, uid, gid, mode)
                for specification in additions:
                    path, host = specification.split("=", 1)
                    if not path.startswith("/data/") or len(path.encode()) > 128:
                        raise ValueError("installation path must be under /data and at most 128 bytes")
                    parent = 0
                    parts = path[6:].split("/")
                    for ordinal, part in enumerate(parts):
                        name = part.encode()
                        if not name or len(name) >= 48 or name in (b".", b"..") or b"\0" in name:
                            raise ValueError("invalid installation name")
                        existing = next((i for i, n in installed.items() if i and n[1:] == (parent, name)), None)
                        final = ordinal == len(parts) - 1
                        if existing is not None:
                            if final or installed[existing][0] != 2:
                                raise ValueError("refusing to overwrite installation target")
                            parent = existing
                            continue
                        index = next((i for i in range(1, nodes) if i not in installed), None)
                        if index is None:
                            raise ValueError("output inode quota exhausted")
                        if final:
                            host = Path(host)
                            if host.is_symlink() or not host.is_file():
                                raise ValueError("installation input must be a regular file")
                            with host.open("rb") as contents:
                                snapshot = os.fstat(contents.fileno())
                                install(image, index, 1, parent, name, snapshot.st_size,
                                        contents.read, 0, 0, 0o755)
                                if revision(os.fstat(contents.fileno())) != revision(snapshot):
                                    raise ValueError("installation source changed")
                        else:
                            install(image, index, 2, parent, name, 0, None, 0, 0, 0o755)
                        parent = index
                image.seek(bitmap * 512)
                image.write(allocated)
                if revision(os.fstat(old.fileno())) != revision(before):
                    raise ValueError("source changed; stop the guest before conversion")
                image.flush()
                validate(image)
                os.fsync(image.fileno())
            except Exception:
                output.unlink()
                raise
    return None
