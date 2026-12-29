#!/usr/bin/env python3
"""HOST synthetic-format/rejection checks, not native visible-output evidence."""
from pathlib import Path
import runpy
import unittest

proof = runpy.run_path(str(Path(__file__).with_name("desktop-visible-output.py")))


class OutputTests(unittest.TestCase):
    def test_padding_channel_order_and_endianness(self):
        decode = proof["decode"]
        masks = (0xff0000, 0xff00, 0xff)
        self.assertEqual(decode(1, 2, 8, 32, 0, masks,
                               b"\x56\x34\x12\xffPAD!\xef\xcd\xab\xffPAD!"),
                         b"\x12\x34\x56\xab\xcd\xef")
        self.assertEqual(decode(1, 1, 4, 32, 1, masks, b"\xff\x12\x34\x56"),
                         b"\x12\x34\x56")

    def test_black_shadow_and_generic_gtk_pixels_are_not_gpu_display_proof(self):
        require = proof["require_minik_pixels"]
        for pixel in (b"\0\0\0", b"\xff\xff\xff", b"\x36\x37\x40"):
            with self.assertRaises(AssertionError):
                require((32, 32, pixel * 1024))
        scene = b"".join(color.to_bytes(3, "big") * 16 for color in (0x363740, 0xff665d, 0x52c783))
        self.assertEqual(proof["require_minik_pixels"]((48, 1, scene)),
                         {"363740": 16, "ff665d": 16, "52c783": 16})

    def test_never_capture_ambient_or_user_desktop(self):
        with self.assertRaises(ValueError):
            proof["capture"](":0", Path("unused.ppm"))


if __name__ == "__main__":
    unittest.main()
