"""Check an extracted or installed CLI using the samples shipped with it."""

import json
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

VERSION = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]


def smoke_test(executable):
    exe = Path(executable).resolve(strict=True)
    samples = exe.parent
    if not (samples / "card.pf").is_file():
        samples = samples.parent / "share/printarium"
    assert subprocess.check_output([exe, "--version"], text=True).strip() == f"prtm {VERSION}"
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp).resolve()
        for file in ("card.pf", "Printarium.pm"):
            shutil.copyfile(samples / file, folder / file)
        check_project(exe, folder)
    print(f"Verified {exe}, layered card and Typst page")


def check_project(exe, folder):
    def build(*args):
        return json.loads(subprocess.check_output([exe, "build", *args, "--json"], cwd=folder))

    direct = build("card.pf")
    assert {f["path"] for f in direct["files"]} == {"card.pdf", "card-marks.pdf"}
    assert direct["schema"] == "printarium.result/3"
    card = build("--out", "layered")["files"][0]
    page = card["pages"][0]
    assert page["trim_mm"] == [80, 50]
    assert {item["layer"] for item in page["bindings"]} == {"Cut", "Crease"}
    assert (folder / "layered/card.pdf").read_bytes().startswith(b"%PDF")
    (folder / "test.typ").write_text("#set page(width: 60mm, height: 40mm, margin: 4mm)\nHello")
    (folder / "test.pf").write_text('emit art.pages("test.typ")')
    pages = build("test.pf", "--out", "pages")["files"][0]["pages"]
    assert len(pages) == 1 and pages[0]["trim_mm"] == [60, 40]


if __name__ == "__main__":
    smoke_test(sys.argv[1])
