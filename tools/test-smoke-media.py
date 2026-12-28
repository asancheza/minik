#!/usr/bin/env python3
"""Check optional private audio capture without changing normal QEMU arguments."""
from pathlib import Path
import unittest
from unittest.mock import patch

from smoke import Minik


class AudioCaptureTests(unittest.TestCase):
    def command(self, **options):
        with patch("smoke.subprocess.Popen") as popen:
            Minik(network=False, cpus=2, **options)
        return popen.call_args.args[0]

    def test_default_and_explicit_none_preserve_command(self):
        command = self.command()
        self.assertEqual(command, self.command(audio=None))
        self.assertNotIn("-audiodev", command)
        self.assertNotIn("AC97,audiodev=minikaudio", command)

    def test_audio_is_additive_and_keeps_caller_arguments(self):
        extra = ("-device", "qemu-xhci,id=proof-usb")
        devices = ("usb-kbd,bus=proof-usb.0", "usb-mouse,bus=proof-usb.0")
        original = self.command(qemu_args=extra, devices=devices)
        command = self.command(audio=Path("/private/proof.wav"), qemu_args=extra,
                               devices=devices)
        index = command.index("-audiodev")
        self.assertEqual(command[index:index + 4], [
            "-audiodev",
            "wav,id=minikaudio,path=/private/proof.wav,out.frequency=48000,out.channels=2,out.format=s16",
            "-device", "AC97,audiodev=minikaudio",
        ])
        self.assertEqual(command[:index] + command[index + 4:], original)
        self.assertEqual(command[command.index(extra[1]) - 1], "-device")
        for device in devices:
            self.assertEqual(command[command.index(device) - 1], "-device")


if __name__ == "__main__":
    unittest.main()
