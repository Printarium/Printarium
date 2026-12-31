# Install Printarium

Choose the installer for your computer. Each package includes `prtm`, Typst, the language server, the PF library, the [illustrated guide](#illustrated-guide) and a sample card. After installing this release, `prtm --version` should print `prtm 0.1.0`.

On a Mac, open [Apple menu → About This Mac](https://support.apple.com/en-us/116943). Choose **Apple silicon** if you see **Chip** followed by an Apple chip name. Choose **Intel** if **Processor** lists an Intel model.

| Platform | Installer | Portable |
| --- | --- | --- |
| Windows x64 | [Setup EXE](https://github.com/Printarium/Printarium/releases/download/v0.1.0/printarium-0.1.0-x86_64-pc-windows-msvc-setup.exe) | [ZIP](https://github.com/Printarium/Printarium/releases/download/v0.1.0/printarium-0.1.0-x86_64-pc-windows-msvc.zip) |
| macOS on Apple silicon | [PKG](https://github.com/Printarium/Printarium/releases/download/v0.1.0/printarium-0.1.0-aarch64-apple-darwin.pkg) | [tar.gz](https://github.com/Printarium/Printarium/releases/download/v0.1.0/printarium-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS on Intel | [PKG](https://github.com/Printarium/Printarium/releases/download/v0.1.0/printarium-0.1.0-x86_64-apple-darwin.pkg) | [tar.gz](https://github.com/Printarium/Printarium/releases/download/v0.1.0/printarium-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux x64 | [DEB for Debian and Ubuntu](https://github.com/Printarium/Printarium/releases/download/v0.1.0/printarium-0.1.0-x86_64-unknown-linux-gnu.deb) | [tar.gz](https://github.com/Printarium/Printarium/releases/download/v0.1.0/printarium-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |

[Windows](#windows) · [macOS and Linux](#macos-and-linux) · [Portable archives](#portable-archives) · [Build a sample](#build-a-sample) · [VS Code](#vs-code) · [Codex](#codex) · [Build from source](../engine/build.md)

## Windows

Run the setup EXE. It installs Printarium for your account under `%LOCALAPPDATA%\Programs\Printarium` by default and adds the installation folder to your user Path. Open a new PowerShell window.

```powershell
Get-Command prtm -All
prtm --version
```

The first path should point to the installed `prtm.exe`. If another copy appears first, check the order of the directories in Path. Restart any editor you opened before installation.

## macOS and Linux

On **macOS**, open the PKG for your chip and follow the installer. It places `prtm` in `/usr/local/bin`. This PKG is unsigned and has no Apple notarization.

On **Debian or Ubuntu**, open a terminal in the download folder. Run this command to install `prtm` in `/usr/bin`. Linux builds require glibc 2.35 or later and `libgcc_s.so.1`.

```sh
sudo apt install ./printarium-0.1.0-x86_64-unknown-linux-gnu.deb
```

On either system, open a new terminal and check the path and version.

```sh
command -v prtm
prtm --version
```

## Portable archives

### Windows ZIP

In Explorer, select the ZIP and choose **Extract All**. Keep the extracted folder in a location such as `C:\Tools\Printarium`. Open PowerShell there and run `.\prtm.exe --version`.

To run `prtm` from other folders, copy the path of the folder containing `prtm.exe`. Search for **Edit environment variables for your account** in Start. Under **User variables**, select **Path → Edit → New** and paste the folder path. Confirm each dialog and open a new PowerShell window.

### macOS and Linux tar.gz

Open a terminal in the folder containing the download. Run the command for your computer to set the package name.

| Computer | Command |
| --- | --- |
| Mac with Apple silicon | `pkg=printarium-0.1.0-aarch64-apple-darwin` |
| Mac with Intel | `pkg=printarium-0.1.0-x86_64-apple-darwin` |
| Linux x64 | `pkg=printarium-0.1.0-x86_64-unknown-linux-gnu` |

In the same terminal, extract the archive and install `prtm` for your account. If your browser already extracted the folder, start at `cd "$pkg"`.

```sh
tar -xzf "$pkg.tar.gz"
cd "$pkg"
mkdir -p "$HOME/.local/bin"
install -m 755 prtm "$HOME/.local/bin/prtm"
export PATH="$HOME/.local/bin:$PATH"
command -v prtm
prtm --version
```

Expect the path to end in `/.local/bin/prtm`. The `export` line affects this shell. To keep the command available in new terminals, add that line once to `~/.zshrc` for Zsh or `~/.bashrc` for interactive Bash.

## Illustrated guide

[Download the Printarium User Guide (PDF)](https://github.com/Printarium/Printarium-Pack/releases/download/v0.1.0/printarium-user-guide-0.1.0.pdf) for a copy you can read without installing the command-line tool.

## Build a sample

Create a project folder in your home directory. Copy `card.pf` and `Printarium.pm` from the location below into that folder.

| Installation | Sample location |
| --- | --- |
| Windows setup | `%LOCALAPPDATA%\Programs\Printarium` by default |
| macOS PKG | `/usr/local/share/printarium` |
| Debian or Ubuntu DEB | `/usr/share/printarium` |
| Portable archive | The extracted folder containing `prtm` or `prtm.exe` |

Run these commands in your new project folder.

```sh
prtm check card.pf
prtm build card.pf
prtm build card.pf --view model
```

Open `build/card.pdf` to see the two patches and `build/card-marks.pdf` to see the cut and crease. Open `review/model/card/model.glb` to see the 90° fold.

The sample `Printarium.pm` combines the artwork and technical paths in a single file.

<!-- example packaged/Printarium.pm -->

```pm
entry Card "card.pf"

export card from Card.card
  take all
```

Run `prtm build --out layered`. Open `layered/card.pdf` in a viewer with a Layers panel. Switch off Cut and Crease to see just the two patches.

[Change the dimensions](../../README.md#your-first-folding-card) · [Write a project](projects.md) · [Read the output](outputs.md)

## VS Code

1. Download [printarium-0.1.0.vsix](https://github.com/Printarium/Printarium/releases/download/v0.1.0/printarium-0.1.0.vsix). In VS Code 1.90 or later, open **Extensions → … → Install from VSIX…** and choose the file.
2. Copy the two [sample source files](#build-a-sample) into a fresh folder and open it. This keeps the project outputs separate from the standalone build. In `card.pf`, hover over `size` for its parameters. In a trusted workspace, run **Printarium: Check** and **Printarium: Build** from the Command Palette.
3. If the extension finds a different copy of `prtm`, set `printarium.executablePath` to the full path of the executable. Run **Printarium: Restart Language Server**.

See [editor integration](editors.md) for snippets, entry and export selection, and other editors.

## Codex

Extract [printarium-skill-0.1.0.zip](https://github.com/Printarium/Printarium/releases/download/v0.1.0/printarium-skill-0.1.0.zip) into `~/.codex/skills/`. On Windows the folder is `%USERPROFILE%\.codex\skills\`. Check that `printarium/SKILL.md` is directly inside it, next to the `printarium/references/` directory.

Start a new session in a writable project folder. Try this request.

> Use $printarium to make a folding card with two 35 × 45 mm panels. Build the print files and model. Check the trim size, the ink plates and the folded depth.

The flat card should measure 70 × 45 mm. At 90° its depth should be 35 mm. See the [skill files](../../skills/printarium/SKILL.md) for the sample and task references.
