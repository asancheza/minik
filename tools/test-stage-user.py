#!/usr/bin/env python3
"""Regression checks for the embedded-ELF equivalence guard."""
import struct
import unittest

from stage_user import load_image, verify


def elf(offset=4096):
    image = bytearray(offset + 4)
    image[:7] = b"\x7fELF\x02\x01\x01"
    struct.pack_into("<HHIQQ", image, 16, 2, 62, 1, 0x400000, 64)
    struct.pack_into("<HH", image, 54, 56, 1)
    struct.pack_into("<IIQQQQQQ", image, 64, 1, 5, offset, 0x400000,
                     0x400000, 4, 8, 4096)
    image[offset:] = b"\x90\x90\x90\xc3"
    return image


class Equivalence(unittest.TestCase):
    def test_nonloadable_debug_bytes_can_be_removed(self):
        original = elf() + b"nonloadable debug information"
        verify(original, elf())

    def test_file_repacking_preserves_loaded_image(self):
        verify(elf(), elf(8192))

    def test_changed_entry_segment_layout_or_bytes_are_rejected(self):
        original = elf()
        # Valid alternate entry, address/physical address, flags, sizes, alignment,
        # and a loadable code byte must each be caught, not just file length.
        for offset, fmt, value in [(24, "<Q", 0x400001), (80, "<Q", 0x3ff000),
                                   (88, "<Q", 0x401000), (68, "<I", 7),
                                   (96, "<Q", 3), (104, "<Q", 9),
                                   (112, "<Q", 1), (4096, "<B", 0xcc)]:
            with self.subTest(offset=offset):
                changed = elf()
                struct.pack_into(fmt, changed, offset, value)
                with self.assertRaises(ValueError):
                    verify(original, changed)

    def test_invalid_load_or_dynamic_image_is_rejected(self):
        for offset, fmt, value in [(96, "<Q", 99), (64, "<I", 3), (112, "<Q", 3)]:
            with self.subTest(offset=offset):
                changed = elf()
                struct.pack_into(fmt, changed, offset, value)
                with self.assertRaises(ValueError):
                    load_image(changed)


if __name__ == "__main__":
    unittest.main()
