"""Assemble and exercise the full native release from a checkout at its root."""

import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

from notices import write_notices
from smoke import VERSION, smoke_test

OUT = Path("build/dist").resolve()
PLATFORMS = {
    "x86_64-pc-windows-msvc": "Windows x64",
    "x86_64-unknown-linux-gnu": "Linux x64",
    "x86_64-apple-darwin": "macOS on Intel",
    "aarch64-apple-darwin": "macOS on Apple silicon",
}


def release_files():
    """Check the public download table against the exact files CI publishes."""
    editor = Path("editors/vscode")
    package = json.loads((editor / "package.json").read_bytes())
    lock = json.loads((editor / "package-lock.json").read_bytes())
    if {package["version"], lock["version"], lock["packages"][""]["version"]} != {VERSION}:
        raise ValueError(f"Expected extension version {VERSION} in both npm manifests")
    files = [f"printarium-{VERSION}.vsix", f"printarium-skill-{VERSION}.zip"]
    for target in PLATFORMS:
        native = ".pkg" if "apple" in target else ".deb"
        suffixes = (".zip", "-setup.exe") if "windows" in target else (".tar.gz", native)
        files.extend(f"printarium-{VERSION}-{target}{suffix}" for suffix in suffixes)
    base = "https://github.com/Printarium"
    expected = {f"{base}/Printarium/releases/download/v{VERSION}/{name}" for name in files}
    expected.add(f"{base}/Printarium-Pack/releases/download/v{VERSION}/printarium-user-guide-{VERSION}.pdf")
    guide = Path("docs/guide/install.md").read_text(encoding="utf8")
    versions = set(re.findall(r"(?:prtm |printarium-(?:skill-)?)(\d+\.\d+\.\d+)", guide))
    if versions != {VERSION}:
        raise ValueError(f"Expected version {VERSION} in the installation examples, got {versions}")
    links = set(re.findall(r"https://github\.com/Printarium/[^/]+/releases/download/[^)\s]+", guide))
    if links != expected:
        raise ValueError(f"Check release links in install.md: {sorted(links ^ expected)}")
    return files


def extras(tmp):
    vsix = Path("build/printarium.vsix")
    with zipfile.ZipFile(vsix) as archive:
        assert json.loads(archive.read("extension/package.json"))["version"] == VERSION
    shutil.copyfile(vsix, OUT / f"printarium-{VERSION}.vsix")
    skill = tmp / "printarium"
    shutil.copytree("skills/printarium", skill, ignore=shutil.ignore_patterns("__pycache__"))
    shutil.copy("LICENSE", skill)
    shutil.make_archive(str(OUT / f"printarium-skill-{VERSION}"), "zip", tmp, skill.name)


def native(tmp, target):
    host = subprocess.check_output(["rustc", "-vV"], text=True).splitlines()
    assert f"host: {target}" in host
    windows = "windows" in target
    binary = "prtm.exe" if windows else "prtm"
    name = f"printarium-{VERSION}-{target}"
    folder = tmp / name
    folder.mkdir()
    shutil.copy2(Path("target/release") / binary, folder / binary)
    shutil.copy("LICENSE", folder)
    shutil.copy("skills/printarium/assets/card.pf", folder)
    shutil.copy("skills/printarium/assets/Printarium.pm", folder)
    (folder / "assets").mkdir()
    for icon in ("prtm.svg", "prtm-dark.svg"):
        shutil.copy(Path("assets") / icon, folder / "assets")
    if windows:
        # ICO stores a 256 px PNG directly after its single directory entry.
        png = Path("editors/vscode/icon.png").read_bytes()
        assert struct.unpack_from(">II", png, 16) == (256, 256)
        header = struct.pack("<HHH4BHHII", 0, 1, 1, 0, 0, 0, 0, 1, 32, len(png), 22)
        (folder / "assets/prtm.ico").write_bytes(header + png)
    shutil.copytree("licenses/typst-assets", folder / "licenses/typst-assets")
    write_notices(folder / "licenses/third-party", target)
    shutil.copytree("library", folder / "library")
    revision = os.environ.get("GITHUB_SHA", "main")
    for doc in (folder / "library").rglob("*.md"):
        text = re.sub(r"\]\((?:\.\./)+(docs/[^)]*|CONTRIBUTING.md)\)",
                      rf"](https://github.com/Printarium/Printarium/blob/{revision}/\1)",
                      doc.read_text(encoding="utf8"))
        doc.write_text(text, encoding="utf8", newline="\n")
    guide = Path(f"build/printarium-user-guide-{VERSION}.pdf")
    if not guide.read_bytes().startswith(b"%PDF-"):
        raise ValueError(f"Expected a PDF at {guide}")
    shutil.copy(guide, folder)
    template = Path("scripts/archive.md.in").read_text(encoding="utf8")
    install = ("add the folder containing `prtm.exe` to your user Path and reopen PowerShell."
               if windows else "add the folder containing `prtm` to your `PATH` first.")
    readme = template.format(version=VERSION, revision=revision, platform=PLATFORMS[target], install=install,
                             shell="PowerShell" if windows else "a terminal",
                             language="powershell" if windows else "sh")
    (folder / "README.md").write_text(readme, encoding="utf8", newline="\n")
    archive = shutil.make_archive(str(OUT / name), "zip" if windows else "gztar", tmp, name)
    check = tmp / "unpacked"
    shutil.unpack_archive(archive, check)
    smoke_test(check / name / binary)


if __name__ == "__main__":
    if sys.argv[1] == "files":
        print(*release_files(), sep="\n")
        sys.exit(0)
    OUT.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=OUT.parent) as temporary:
        if sys.argv[1] == "extras":
            extras(Path(temporary))
        else:
            native(Path(temporary), sys.argv[1])
