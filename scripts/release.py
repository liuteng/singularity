"""Build and validate the portable archives. No network access or publishing."""

import argparse
import hashlib
import plistlib
import re
import stat
import struct
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
VERSION = re.search(r'^version = "(\d+\.\d+\.\d+)"$', MANIFEST, re.M)[1]
TAG = "v" + VERSION
MAC = f"Singularity-{TAG}-macOS-Universal.zip"
WINDOWS = f"Singularity-{TAG}-Windows-x64.zip"
WIN_FILES = {
    "Singularity.exe": None,
    "LICENSE.txt": ROOT / "LICENSE",
    "Lucide-LICENSE.txt": ROOT / "apps/desktop/assets/icons/LICENSE",
    "README.txt": ROOT / "docs/windows-portable.txt",
    "verify-windows.ps1": ROOT / "scripts/verify-windows.ps1",
}
CONTENTS = "Singularity.app/Contents/"
MAC_EXE = CONTENTS + "MacOS/Singularity"
MAC_FILES = {
    MAC_EXE,
    CONTENTS + "Info.plist",
    CONTENTS + "_CodeSignature/CodeResources",
    CONTENTS + "Resources/LICENSE.txt",
    CONTENTS + "Resources/Lucide-LICENSE.txt",
    CONTENTS + "Resources/Singularity.icns",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_pe(data):
    require(len(data) >= 64 and data[:2] == b"MZ", "Missing Windows executable")
    pe = struct.unpack_from("<I", data, 60)[0]
    require(64 <= pe <= len(data) - 94, "Invalid PE header")
    require(data[pe : pe + 6] == b"PE\x00\x00\x64\x86", "Expected x64 PE")
    require(struct.unpack_from("<H", data, pe + 24)[0] == 0x20B, "Expected PE32+")
    require(struct.unpack_from("<H", data, pe + 24 + 68)[0] == 2, "Expected Windows GUI")


def check_macos(z):
    require(z.getinfo(MAC_EXE).external_attr >> 16 & stat.S_IXUSR, "Missing executable bit")
    info = plistlib.loads(z.read(CONTENTS + "Info.plist"))
    require(info["CFBundleShortVersionString"] == VERSION, "Version mismatch in Info.plist")
    with z.open(MAC_EXE) as f:
        header = f.read(48)
    require(len(header) == 48 and header[:8] == struct.pack(">II", 0xCAFEBABE, 2),
            "Expected Universal 2 Mach-O")
    cpus = {struct.unpack_from(">I", header, offset)[0] for offset in (8, 28)}
    require(cpus == {0x01000007, 0x0100000C}, "Expected x86_64 and arm64")


def check_archive(archive):
    require(archive.name in (MAC, WINDOWS), "Unexpected archive name")
    expected = set(WIN_FILES) if archive.name == WINDOWS else MAC_FILES
    with zipfile.ZipFile(archive) as z:
        names = z.namelist()
        require(len(set(names)) == len(names), "Duplicate ZIP entry")
        require({n for n in names if not n.endswith("/")} == expected, "Unexpected archive layout")
        for entry in z.infolist():
            require(not stat.S_ISLNK(entry.external_attr >> 16), "Unexpected symbolic link")
            if entry.is_dir():
                require(any(n.startswith(entry.filename) for n in expected), "Unexpected directory")
        require(z.testzip() is None, "Invalid ZIP checksum")
        if archive.name == WINDOWS:
            with z.open("Singularity.exe") as f:
                check_pe(f.read(4096))
        else:
            check_macos(z)


def windows(executable, directory):
    with executable.open("rb") as f:
        check_pe(f.read(4096))
    directory.mkdir(parents=True, exist_ok=True)
    archive = directory / WINDOWS
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for name, source in WIN_FILES.items():
            z.write(source or executable, name)
    check_archive(archive)
    print(archive)


def pair(directory):
    names = {p.name for p in directory.glob("*.zip")}
    require(names == {MAC, WINDOWS}, "Need both matching platform ZIPs")
    lines = []
    for name in (MAC, WINDOWS):
        archive = directory / name
        check_archive(archive)
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        lines.append(f"{digest}  {name}\n")
    (directory / "SHA256SUMS.txt").write_bytes("".join(lines).encode("ascii"))
    print("".join(lines), end="")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["version", "macos", "windows", "pair"])
    parser.add_argument("--directory", type=Path, default=ROOT / "target/dist")
    parser.add_argument("--exe", type=Path)
    args = parser.parse_args()
    if args.command == "version":
        print(VERSION)
    elif args.command == "macos":
        check_archive(args.directory / MAC)
    elif args.command == "windows":
        if not args.exe:
            parser.error("windows requires --exe")
        windows(args.exe, args.directory)
    else:
        pair(args.directory)


if __name__ == "__main__":
    main()
