"""Collect the licenses of the native prtm build from Cargo's local sources."""

import io
import json
import re
import shutil
import subprocess
import zlib
from pathlib import Path


def dependencies(target):
    # Cargo tree resolves features for this build without unifying dev dependencies.
    flags = ["--locked", "--all-features"]
    tree = subprocess.check_output([
        "cargo", "tree", *flags, "--target", target, "--edges", "normal,build",
        "--prefix", "none", "--format", "{p}",
    ]).decode()
    wanted = set(re.findall(r"^(\S+) v(\S+)", tree, re.M))
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", *flags, "--format-version", "1", "--filter-platform", target,
    ]))
    crates = {(p["name"], p["version"]): p for p in metadata["packages"]}
    return [crates[key] for key in sorted(wanted) if crates[key]["id"] != metadata["resolve"]["root"]]


def theme_licenses(crate):
    # two-face's bincode payload contains two vectors of (enum, text, path).
    source = crate / "generated/acknowledgements_full.bin"
    data = io.BytesIO(zlib.decompress(source.read_bytes()))

    def size():
        return int.from_bytes(data.read(8), "little")

    for _ in range(2):
        for _ in range(size()):
            data.read(4)
            text = data.read(size())
            path = data.read(size()).decode()
            if not path or not text:
                raise ValueError(f"Missing license in {source}")
            yield path, text
    if data.read():
        raise ValueError(f"Unexpected acknowledgements in {source}")


def write_notices(destination: Path, target: str):
    crates = dependencies(target)
    roots = {p["name"]: Path(p["manifest_path"]).parent for p in crates}
    (destination / "texts").mkdir(parents=True)
    shutil.copyfile("licenses/credits.txt", destination / "credits.txt")
    seen = {(Path("licenses/typst-assets") / s).read_bytes(): f"../typst-assets/{s}"
            for s in ("LICENSE", "NOTICE")}

    def link(label, content):
        if content not in seen:
            name = re.sub("[^a-z0-9]+", "-", label.lower()).strip("-")
            path = f"texts/{len(seen):03}-{name}.txt"
            (destination / path).write_bytes(content)
            seen[content] = path
        return f"[{label}]({seen[content]})"

    # Some crates declare standard terms but omit their text from the crate.
    shared = {
        "Apache-2.0": ("encoding_rs", "LICENSE-APACHE"),
        "Apache-2.0 WITH LLVM-exception": ("ar_archive_writer", "LICENSE.txt"),
        "MIT": ("adler2", "LICENSE-MIT"),
        "0BSD": ("adler2", "LICENSE-0BSD"),
        "CC0-1.0": ("krilla", "icc/LICENSE"),
        "BSD-3-Clause": ("alloc-no-stdlib", "LICENSE"),
    }
    extra = {"brotli-decompressor": "MIT", "typst-utils": "Apache-2.0 WITH LLVM-exception"}
    notice = re.compile(r"(^|_)((un)?licen[cs]e|authors|notice|copyright|copying)([-_.]|$)", re.I)
    index = [
        "# Third-party software notices", "",
        f"The full build for {target} uses {len(crates)} Rust packages, including build dependencies.",
        "This software is based in part on the work of the Independent JPEG Group.", "",
        "[Source credits](credits.txt) · [Syntax and theme notices](assets.md) · "
        "[Typst assets](../typst-assets/NOTICE)", "",
        "| Package | Declared license | Texts and notices |",
        "| --- | --- | --- |",
    ]
    for p in crates:
        name, version, terms = p["name"], p["version"], p["license"]
        folder = Path(p["manifest_path"]).parent
        if name == "comemo-macros":
            folder = roots["comemo"]
        files = sorted(q for q in folder.rglob("*")
                       if (q.parent.name == "LICENSES" or notice.search(q.name))
                       and "tests" not in q.relative_to(folder).parts and q.is_file())
        links = [link(q.relative_to(folder).as_posix(), q.read_bytes()) for q in files]
        additional = extra.get(name)
        if not any(q.parent == folder for q in files):
            links.append(", ".join(p["authors"]))
            additional = terms
        for term in re.split(" OR |/", additional) if additional else ():
            donor, source = shared[term]
            content = (roots[donor] / source).read_bytes()
            if term == "0BSD":
                content = content.split(b"\n\n", 1)[1]
            links.append(link(term, content))
        if name == "typst-library":
            links.append(link("lipsum (MIT)", (roots["lipsum"] / "LICENSE").read_bytes()))
        url = f"https://crates.io/crates/{name}/{version}"
        index.append(f"| [{name} {version}]({url}) | {terms} | {' · '.join(links)} |")

    assets = ["# Syntax and theme notices", "", "| Asset | Terms |", "| --- | --- |"]
    for path, text in theme_licenses(roots["two-face"]):
        assets.append(f"| {path} | {link('License', text)} |")
    for file, lines in [("README.md", index), ("assets.md", assets)]:
        (destination / file).write_text("\n".join(lines) + "\n", encoding="utf8", newline="\n")
