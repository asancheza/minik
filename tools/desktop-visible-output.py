#!/usr/bin/env python3
"""Capture only a private X11 display's presented pixels, never GPU resources."""
import ctypes
import ctypes.util
import time
from collections import Counter


class XImage(ctypes.Structure):
    _fields_ = [
        ("width", ctypes.c_int), ("height", ctypes.c_int),
        ("xoffset", ctypes.c_int), ("format", ctypes.c_int),
        ("data", ctypes.c_void_p), ("byte_order", ctypes.c_int),
        ("bitmap_unit", ctypes.c_int), ("bitmap_bit_order", ctypes.c_int),
        ("bitmap_pad", ctypes.c_int), ("depth", ctypes.c_int),
        ("bytes_per_line", ctypes.c_int), ("bits_per_pixel", ctypes.c_int),
        ("red_mask", ctypes.c_ulong), ("green_mask", ctypes.c_ulong),
        ("blue_mask", ctypes.c_ulong),
    ]


def decode(width, height, pitch, bits, byte_order, masks, data):
    if bits not in (24, 32) or width <= 0 or height <= 0 or pitch < width * (bits // 8):
        raise ValueError("unsupported private X11 image format")
    if len(data) != pitch * height or any(mask == 0 for mask in masks):
        raise ValueError("invalid private X11 image")
    output = bytearray(width * height * 3)
    shifts = [(mask & -mask).bit_length() - 1 for mask in masks]
    if any((mask >> shift) != 255 for mask, shift in zip(masks, shifts)):
        raise ValueError("private X11 image must have 8-bit RGB channels")
    for y in range(height):
        for x in range(width):
            at = y * pitch + x * (bits // 8)
            pixel = int.from_bytes(data[at:at + bits // 8], "little" if byte_order == 0 else "big")
            dst = (y * width + x) * 3
            for channel, (mask, shift) in enumerate(zip(masks, shifts)):
                output[dst + channel] = (pixel & mask) >> shift
    return bytes(output)


def capture(display_name, destination):
    # Never attach to the user's desktop or an ambient DISPLAY.
    if display_name != ":99":
        raise ValueError("only this runner's private Xvfb :99 may be captured")
    name = ctypes.util.find_library("X11")
    if not name:
        raise RuntimeError("private visible-output proof requires libX11")
    lib = ctypes.CDLL(name)
    lib.XOpenDisplay.argtypes = [ctypes.c_char_p]
    lib.XOpenDisplay.restype = ctypes.c_void_p
    lib.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
    lib.XDefaultRootWindow.restype = ctypes.c_ulong
    for function in (lib.XDisplayWidth, lib.XDisplayHeight):
        function.argtypes = [ctypes.c_void_p, ctypes.c_int]
        function.restype = ctypes.c_int
    lib.XGetImage.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_int,
                             ctypes.c_uint, ctypes.c_uint, ctypes.c_ulong, ctypes.c_int]
    lib.XGetImage.restype = ctypes.POINTER(XImage)
    lib.XDestroyImage.argtypes = [ctypes.POINTER(XImage)]
    lib.XCloseDisplay.argtypes = [ctypes.c_void_p]
    display = lib.XOpenDisplay(display_name.encode())
    if not display:
        raise RuntimeError("private Xvfb display unavailable")
    image = None
    try:
        width, height = lib.XDisplayWidth(display, 0), lib.XDisplayHeight(display, 0)
        image = lib.XGetImage(display, lib.XDefaultRootWindow(display), 0, 0, width, height,
                              ctypes.c_ulong(-1).value, 2)
        if not image:
            raise RuntimeError("private X11 presented-image capture failed")
        value = image.contents
        pixels = decode(width, height, value.bytes_per_line, value.bits_per_pixel,
                        value.byte_order, (value.red_mask, value.green_mask, value.blue_mask),
                        ctypes.string_at(value.data, value.bytes_per_line * height))
        destination.write_bytes(f"P6\n{width} {height}\n255\n".encode() + pixels)
        return width, height, pixels
    finally:
        if image:
            lib.XDestroyImage(image)
        lib.XCloseDisplay(display)


def require_minik_pixels(image):
    """Reject black shadows and generic GTK chrome; require actual WM controls."""
    width, height, pixels = image
    if len(pixels) != width * height * 3:
        raise ValueError("invalid visible-output image length")
    colors = Counter(pixels[i:i + 3] for i in range(0, len(pixels), 3))
    expected = (0x363740, 0xff665d, 0x52c783)
    counts = {f"{color:06x}": colors[color.to_bytes(3, "big")] for color in expected}
    if min(counts.values()) < 16:
        raise AssertionError(f"private presented output lacks Minik window pixels: {counts}")
    return counts


def await_presented(destination, previous=None, timeout=5):
    deadline = time.monotonic() + timeout
    last_error = "no presented image"
    while True:
        image = capture(":99", destination)
        try:
            counts = require_minik_pixels(image)
            changed = 0
            if previous is not None:
                if image[:2] != previous[:2]:
                    raise AssertionError("private display dimensions changed during input proof")
                changed = sum(previous[2][i:i+3] != image[2][i:i+3]
                              for i in range(0, len(image[2]), 3))
                if changed < 64:
                    raise AssertionError(f"only {changed} presented pixels changed after PS/2 input")
            return image, counts, changed
        except AssertionError as error:
            last_error = str(error)
        if time.monotonic() >= deadline:
            raise AssertionError(last_error)
        time.sleep(0.05)
