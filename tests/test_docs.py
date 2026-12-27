"""Check the repository links used by the guides without accessing the network."""

import re
import unittest
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
LINK = re.compile(r'\]\(([^)]+)\)|(?:href|src)="([^"]+)"')


def prose(path):
    """Skip fenced examples, which can contain shell comments and sample URLs."""
    fence = None
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        marker = line.lstrip()[:3]
        if fence:
            if marker == fence:
                fence = None
        elif marker in ("~~~", "```"):
            fence = marker
        else:
            yield number, line


def headings(path):
    for _, line in prose(path):
        if match := re.match(r"^#+\s+(.+)", line):
            yield re.sub(r"[^\w -]", "", match[1].lower()).replace(" ", "-")


class Documentation(unittest.TestCase):
    def test_portable_windows_command(self):
        # The extracted ZIP has no scripts/ directory.
        readme = (ROOT / "docs/windows-portable.txt").read_text(encoding="utf-8")
        guide = (ROOT / "docs/windows.md").read_text(encoding="utf-8")
        command = r".\verify-windows.ps1 -Executable .\Singularity.exe"
        self.assertIn(command, readme.splitlines())
        self.assertIn(command, guide.splitlines())
        self.assertIn(command + " -Live", guide.splitlines())

    def test_local_links_and_images(self):
        guides = [*ROOT.glob("*.md"), *ROOT.glob("docs/**/*.md"), *ROOT.glob("apps/*/README.md")]
        for source in guides:
            for number, line in prose(source):
                for match in LINK.finditer(line):
                    link = match[1] or match[2]
                    url = urlsplit(link)
                    if url.scheme or url.netloc:
                        continue
                    with self.subTest(file=str(source.relative_to(ROOT)), line=number, link=link):
                        path = (source.parent / unquote(url.path)).resolve() if url.path else source
                        self.assertTrue(path.is_relative_to(ROOT) and path.exists())
                        if url.fragment and path.suffix == ".md":
                            self.assertIn(unquote(url.fragment), set(headings(path)))
