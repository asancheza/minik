#!/usr/bin/env python3
"""Focused regression tests for descriptive reference-region measurements."""
import importlib.util
from pathlib import Path
import unittest

from PIL import Image


spec = importlib.util.spec_from_file_location(
    "web_compare", Path(__file__).with_name("web-compare.py"))
compare = importlib.util.module_from_spec(spec)
spec.loader.exec_module(compare)


class ReferenceRegions(unittest.TestCase):
    def test_threshold_and_partial_viewport_geometry(self):
        difference = Image.new("RGB", (4, 3), (32, 32, 32))
        difference.putpixel((0, 1), (33, 33, 33))
        regions = compare.reference_region_differences(difference, [{
            "visible": True, "tag": "A", "text": "Learn more",
            "x": -0.5, "y": 0.5, "width": 2, "height": 1.25,
        }])
        self.assertEqual(len(regions), 1)
        self.assertEqual(regions[0]["clipped_pixel_rectangle"], [0, 0, 2, 2])
        self.assertEqual(regions[0]["mean_absolute_rgb_difference_0_255"], 32.25)
        self.assertEqual(regions[0]["pixels_above_channel_difference_32_percent"], 25)
        self.assertEqual(
            compare.pixel_differences(difference)["pixels_above_channel_difference_32_percent"],
            8.3333)

    def test_hidden_offscreen_and_old_metadata_do_not_invent_regions(self):
        geometry = {"x": 0, "y": 0, "width": 2, "height": 2}
        difference = Image.new("RGB", (4, 3), "white")
        self.assertEqual(compare.reference_region_differences(difference, [
            {**geometry, "visible": False},
            geometry,
            {**geometry, "visible": True, "x": 4},
            {**geometry, "visible": True, "y": -2},
        ]), [])

    def test_invalid_visible_geometry_is_an_error(self):
        geometry = {"visible": True, "x": 0, "y": 0, "width": 2, "height": 2}
        difference = Image.new("RGB", (4, 3), "black")
        for change in ({"x": float("nan")}, {"y": float("inf")}, {"width": "2"},
                       {"height": 0}, {"width": -1}, {"x": True}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                compare.reference_region_differences(difference, [{**geometry, **change}])


if __name__ == "__main__":
    unittest.main()
