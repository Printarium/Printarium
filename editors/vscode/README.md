# Printarium for VS Code

The extension provides syntax highlighting, bracket matching, indentation, line comments and snippets for PF and PM. In a trusted workspace, the language server adds semantic highlighting, completions, signature help, hover information and Go to Definition. It checks edits before you save.

## Getting started

1. Install VS Code 1.90 or later. Run `prtm --version` to confirm that Printarium 0.1.0 is available. For Typst support, use a build with the `typeset` feature.
2. In the Extensions view, choose **Install from VSIX…** from the menu and open printarium.vsix. The extension finds prtm on PATH by default. To use a specific executable, set `printarium.executablePath` to its absolute path in your user settings.
3. Open a folder containing Printarium.pm or open a .pf file directly. In Restricted Mode, only static editing features are available.

## Working with PF and PM

Start a new file named `card.pf`, type `pfpart` and accept the snippet. **Printarium: Plan** lists the files without writing them. **Printarium: Build** exports the design to `build/`. To name the PDF yourself, open the containing folder and save this project as `Printarium.pm`.

```pm
entry Card "card.pf"
export cards from Card.card
  take art
  format pdf
  files group
```

Here `Card` is a project entry and `card` is the name after `emit` in the PF file. The PDF is `build/cards.pdf`. Use **Trigger Suggest** after `Card.` for group names, or after `format ` for file formats.

## Editing PF and PM

Use a matching build of `prtm` and the VSIX. The language features come from `prtm lsp`. After changing executables, run **Printarium: Restart Language Server**.

- Type `input w: Le` and accept `Length`. Input declarations offer scalar types. Function signatures also offer records and type parameters.
- Type `draw.fi` in an expression and accept `fill`. Press Tab to move through the required arguments. Existing parentheses stay in place.
- Inside `part(stock, fr`, accept `front` to insert `front = `. **Trigger Parameter Hints** shows the active parameter, including its type and any default. Hover over a local variable to inspect its inferred type.
- Type `import ` for local PF modules. After `import std.layout.` choose `align` to call `align.fit`. To call `fit` directly, write `from std.layout.align import fit`. In PM, use **Trigger Suggest** inside the quotes in `entry Card "./"` for local paths.

Semantic highlighting distinguishes module names, type parameters, variants, properties and named arguments. The theme chooses the colors.

### Project tools

- **Go to Symbol in Editor** and **Go to Symbol in Workspace** find declarations. Use **Rename Symbol** on a function, parameter, field, PF input or named output group. **Find All References** includes unopened callers and PM uses of PF names.
- **Format Document** and **Format Selection** keep comments, literal values and logical line breaks. For automatic formatting on save, enable `editor.formatOnSave` for PF and PM.
- Hover over a function for notes and an example. Put `//` comments directly before your function to share documentation with callers. Inlay hints show inferred binding types.
- Use **Quick Fix** on a diagnostic for supported spelling, delimiter and unit corrections. Check which physical unit you intended before accepting a replacement.
- Use **Quick Fix** to import an unresolved name or remove an unused import. **Organize Imports** removes unused names and sorts imports.
- Hover over a length or angle for equivalent units. The color picker edits the hex appearance in `rgb`, `color.rgb` and `spot`, preserving the ink name.
- In PM, hover over an output group for the marks, part keys and inks visible in its PF expressions. Completion offers technical layers, spot names and compatible process names. Computed mark names may require a build to verify.

## Snippets

| Prefix | Expansion |
| --- | --- |
| pfpart | Rectangular part with a black dot |
| pfmodule, pffn | Public function in a module or a typed function with an indented body |
| pfimport, pffrom | Import a module under an alias or select names from it |
| pfemit | Emit a named output group |
| pfjoin | Crease joining two named panels |
| pfinput, pfrequire | Typed input or a design constraint |
| pffor, pffold | Produce one item per iteration or carry a value between iterations |
| pfrecord, pfchoice | Declare a record or a choice type |
| pfif, pfmatch | Branch on a Boolean or match the variants of a choice |
| pfpages, pfframe, pfsaddle | Document, clipped frame or imposed booklet |
| pmentry, pminput, pmexport | Register an entry, add one with an input override, or export a named group |
| pmmap | Name a PDF layer for a selected mark |
| pmprofile, pmx4 | Register a local ICC profile or select one for PDF/X-4 |
| pmtypst | Declare a Typst document's dependencies and fonts |

## Commands

Type `Printarium` in the Command Palette. The status bar shows the current selection. The Run button in the editor title bar starts a build.

| Command | Action |
| --- | --- |
| Check | Validate inputs, modules and project declarations. |
| Plan | Inspect the files and checks without publishing. |
| Build | Write the selected files. The Printarium output channel displays the structured result. |
| Build with Record | Choose a local JSON object for one build. |
| Select Entry | Choose a PM entry to review in the proof view. **All entries** resets all selections. |
| Select Export | Choose an explicit PM export. A selected entry narrows the list. |
| Select View | Choose proof, artwork, tool, plates, softproof, model, textures or SVG. **Export files** returns to regular exports. |
| Open Output Folder | Reveal the last successful output for this selection. |
| Restart Language Server | Restart prtm and synchronize open PF and PM files. |

The active PM file is the project. For PF files, the extension uses `Printarium.pm` at the workspace folder root when present. Otherwise it builds the active PF file in its own directory. For a subset of regular exports, Build asks for a separate ZIP path.

To see the encoded pages of a PDF export as PNG images, choose that export and select **proof**. Choose **All exports** before switching back to design views. For **softproof**, enter a PM profile key when prompted or set `printarium.softproofProfile` in workspace settings.

Diagnostics use unsaved editor buffers. Commands that read from disk ask to save modified files first. Use the CLI for custom output directories.

## Build and test

At the repository root, run `cargo build --release --locked --all-features` to build the CLI. With Node.js 24 and npm installed, run the following commands in `editors/vscode/`.

```sh
npm ci
npm test
npm run package
```

The package at `build/printarium.vsix` under the repository root contains the language client and third-party licenses. Install the CLI separately.

To test the packaged extension in isolation, set both environment variables.

| Variable | Value |
| --- | --- |
| VSCODE_EXECUTABLE | Absolute path to the VS Code desktop executable (Code.exe on Windows) |
| PRTM_EXECUTABLE | Absolute path to the prtm executable you just built |

Run `npm run test:installed`. The test creates its own user data directory, extension directory and synthetic project. It checks Restricted Mode, language server features and builds. The test removes its temporary files on success and keeps them for diagnosis on failure.
