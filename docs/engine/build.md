# Building Printarium from source

Run these commands from the repository root, which contains [Cargo.toml](../../Cargo.toml) and [Cargo.lock](../../Cargo.lock). Printarium uses Rust 2024. You need a stable toolchain that supports this edition, Cargo and a system linker. Windows, Linux and macOS use the same lockfile.

## Choose a build

| Build | Command | Includes |
| --- | --- | --- |
| Base | cargo build --release --locked | PF, PM, multipage PDF input and output, dielines, artwork, separations, models and the language server |
| Full | cargo build --release --locked --all-features | All base features plus single-page Typst fragments and multipage Typst documents |
| Development | cargo build --locked | A debug build of the compiler and CLI under target/debug |

Both release builds write to target/release. To keep a binary with typesetting support after testing both variants, build the full version last. If CARGO_TARGET_DIR is set, Cargo uses that directory in place of target.

## Verify the binary

From the repository root, invoke the binary by its build path to avoid picking up another installation on PATH.

### Windows PowerShell

```powershell
cargo build --release --locked --all-features
.\target\release\prtm.exe --version
.\target\release\prtm.exe check tests/fixtures/fold.pf
.\target\release\prtm.exe build tests/fixtures/fold.pf --view model --out review/fold/model
```

### macOS and Linux

```sh
cargo build --release --locked --all-features
./target/release/prtm --version
./target/release/prtm check tests/fixtures/fold.pf
./target/release/prtm build tests/fixtures/fold.pf --view model --out review/fold/model
```

Both examples build the same folding card. The last command prints the path to model.glb. The right panel folds about the crease. See the [geometry reference](../quality/geometry.md) for its expected position.

## Install for the current user

```sh
cargo install --path . --locked --all-features
prtm --version
```

By default, Cargo installs the executable in .cargo/bin under your home directory. If Windows reports that the file is in use, stop any language servers using that executable and retry the install.

## Typst and fonts

The typeset feature compiles Typst into prtm. The [build script](../../build.rs) extracts Libertinus Serif Regular, Libertinus Serif Bold and New Computer Modern Math from the pinned font package. It checks the SHA-256 digest of each file before embedding it. See the [font licenses](../../licenses/README.md).

The full build starts a worker from the same executable. Use `art.typst` for a fragment and `art.pages("book.typ")` for a [complete document](../pf/graphics.md#multipage-documents). Declare other input files and fonts in [Printarium.pm](../guide/projects.md#shared-typst-documents). A self-contained document needs only the PF entry and the .typ file.

With the base build, use `art.pages("book.pdf")` to read an existing PDF. A dieline that depends only on fixed fragment dimensions also builds without Typst. Reading the fragment’s natural size or baseline requires the full build.

## Editors and platforms

The [VS Code extension](../../editors/vscode/README.md#build-and-test) ships as a separate VSIX and invokes the local prtm executable. Both base and full builds include the language server.

The [test matrix](../quality/testing.md) covers both builds on Windows x64, Linux x64, Intel Macs and Apple silicon.

## Release archives

Run [CI](../../.github/workflows/ci.yml) manually on a branch to build four native installers, their portable archives, the VS Code extension and the Codex skill. Download them from the run’s **Artifacts** section. Each native job unpacks its archive, runs the [sample builds](../../scripts/smoke.py), installs the package, repeats the builds and removes the installation. The jobs use [Inno Setup on Windows](../../scripts/windows/install.ps1), [pkgbuild and productbuild on macOS, and dpkg-deb on Linux](../../scripts/install-unix.sh).

Before tagging a release, run `python scripts/package.py files` with Python 3.11 or later. It checks the VS Code package and lockfile versions against `Cargo.toml`, verifies the [download links](../guide/install.md) and lists the files CI will publish. Publish the guide in Printarium Pack under the same tag first. Push a tag named `v` followed by the version. After all jobs pass, CI publishes the listed files, downloads them again and compares each one with the build output.

To reproduce a native archive locally, build the full CLI, then put the matching `printarium-user-guide-<version>.pdf` from Pack in `build/`. Run `python scripts/package.py <target>` using the host triple from `rustc -vV`. The [packager](../../scripts/package.py) writes to `build/dist/` and collects [license notices](../../scripts/notices.py) for that target.
