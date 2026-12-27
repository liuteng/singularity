"""Portable package contract. Fixtures contain headers only and never execute."""

import contextlib
import hashlib
import io
import plistlib
import struct
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import release


def pe_header(arch=0x8664, subsystem=2):
    data = bytearray(512)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 60, 64)
    struct.pack_into("<4sH", data, 64, b"PE\x00\x00", arch)
    struct.pack_into("<H", data, 88, 0x20B)
    struct.pack_into("<H", data, 156, subsystem)
    return data


class PortableRelease(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.out = Path(temp.name)
        self.mac = self.out / release.MAC
        self.win = self.out / release.WINDOWS
        self.sums = self.out / "SHA256SUMS.txt"
        exe = self.out / "test.exe"
        exe.write_bytes(pe_header())
        with contextlib.redirect_stdout(io.StringIO()):
            release.windows(exe, self.out)

    def make_mac(self, version=release.VERSION, arm=0x0100000C, mode=0o755):
        header = struct.pack(">II", 0xCAFEBABE, 2)
        for arch in (0x01000007, arm):
            header += struct.pack(">IIIII", arch, 0, 0, 0, 0)
        info = plistlib.dumps({"CFBundleShortVersionString": version})
        with zipfile.ZipFile(self.mac, "w") as z:
            for name in release.MAC_FILES:
                entry = zipfile.ZipInfo(name)
                entry.external_attr = mode << 16
                z.writestr(entry, header if name == release.MAC_EXE else info)

    def test_both_archives_and_checksums(self):
        self.make_mac()
        with contextlib.redirect_stdout(io.StringIO()):
            release.pair(self.out)
        for filename in (self.mac, self.win):
            digest = hashlib.sha256(filename.read_bytes()).hexdigest()
            self.assertIn(f"{digest}  {filename.name}\n", self.sums.read_text())
        with zipfile.ZipFile(self.win) as z:
            self.assertEqual(z.read("README.txt"), (release.ROOT / "docs/windows-portable.txt").read_bytes())

    def test_incomplete_or_mixed_pair(self):
        with self.assertRaises(ValueError):
            release.pair(self.out)
        self.make_mac()
        (self.out / "another-version.zip").touch()
        with self.assertRaises(ValueError):
            release.pair(self.out)
        self.assertFalse(self.sums.exists())

    def test_reject_preview(self):
        self.make_mac()
        self.win.rename(self.win.with_name(self.win.stem + "-preview.zip"))
        with self.assertRaises(ValueError):
            release.pair(self.out)

    def test_macos_metadata_and_architecture(self):
        for change in ({"version": "0.0.0"}, {"arm": 0x01000007}, {"mode": 0o644}):
            self.make_mac(**change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                release.check_archive(self.mac)

    def test_reject_non_gui_or_non_x64_executable(self):
        for data in (b"MZ", pe_header(arch=0xAA64), pe_header(subsystem=3)):
            with self.assertRaises(ValueError):
                release.check_pe(data)

    def test_reject_runtime_state(self):
        with zipfile.ZipFile(self.win, "a") as z:
            z.writestr("settings.json", "{}")
        with self.assertRaises(ValueError):
            release.check_archive(self.win)

    def test_reject_extra_directory(self):
        self.make_mac()
        with zipfile.ZipFile(self.mac, "a") as z:
            z.writestr("../", b"")
        with self.assertRaises(ValueError):
            release.check_archive(self.mac)

    def test_reject_symlinks(self):
        self.make_mac(mode=0o120755)
        with self.assertRaises(ValueError):
            release.check_archive(self.mac)
