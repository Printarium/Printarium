# Editor integration

PF designs use .pf and Printarium Marks files use .pm. The language server shares the command-line parser and type checker. An editor can open a module that contains only functions or a project with several entry points.

## VS Code

1. [Install the VSIX](install.md#vs-code). If you have several copies of prtm, set `printarium.executablePath` in your user settings to the absolute path of the one you want.
2. Open the project folder. Type `pfpart` to start a design, `pffor` for an array loop or `pmentry` to register an entry in Printarium.pm. Restricted Mode supports highlighting, bracket matching, comments and snippets.
3. In a trusted workspace, run **Printarium: Check**, **Printarium: Plan** or **Printarium: Build** from the Command Palette. **Open Output Folder** takes you to the current output.

The extension uses the active PM file, or `Printarium.pm` in the workspace folder when editing a PF file. Without a project it builds the active PF file in its own directory. **Build with Record** supplies a local JSON record for one invocation.

Use `pfpages` for a document, `pfframe` for a clipped drawing or blank page and `pfsaddle` for duplex sheets. A dot after a Graphic, Blank, Part or record lists its fields. Group names and local bindings have separate references.

### Writing a function call

Save the following design as `card.pf`. The language server checks the current buffer while you edit.

```pf
input w: Length = 40mm
stock = flat(size(w, 50mm))
dot = fill(disk(point(10mm, 10mm), 3mm), color.black())
emit card = [part(stock, front = [dot])]
```

1. Replace `Length` with `Le` and choose **Trigger Suggest**. An entry input offers the six scalar types. Function parameters also accept composite and user-defined types.
2. Hover over `stock` to see its inferred type. Type `stock.` in an expression to inspect fields such as `region` and `thickness`.
3. In the last line, delete `front = [dot]` and type `fr`. Accept `front`, then type `[dot]`. **Trigger Parameter Hints** shows the selected parameter of `part`. A parameter already supplied elsewhere in the call is omitted from suggestions.

Function completions insert tab stops for required arguments in clients with snippet support. Use Tab to move between them. Existing parentheses are preserved.

Use `pfemit`, `pfif` and `pfchoice` for groups, conditionals and choice declarations. See the [complete snippet list](../../editors/vscode/README.md#snippets).

### Importing PF modules

Type `pfimport` for a module alias or `pffrom` for selected names. **Trigger Suggest** after `import ` lists local modules and folders. After `import std.layout.` choose `align` to call `align.fit`. For a direct call, use **Trigger Suggest** after `from std.layout.align import ` and choose `fit`. See [PF imports](../pf/language.md#imports) and the [bundled library](../../library/README.md).

Use **Quick Fix** on an unresolved name to review matching imports. You can remove an unused import individually or run **Organize Imports** to remove unused names and sort consecutive imports. It leaves commented declarations in place. In a PM entry such as `entry Card "./"`, **Trigger Suggest** completes quoted paths with forward slashes.

In `from tools import scale as twice`, **Go to Definition** on `twice` opens `scale` in `tools.pf`. **Rename Symbol** on `twice` updates the local alias and calls in this file. To rename the exported function and update its importers, start the rename on `scale`.

### Documentation, measurements and colors

Hover over a function to read its signature, purpose and an example call. Completion and signature help use the same notes. To document your own function, place consecutive `//` lines immediately above the declaration. A blank line separates unrelated comments. **Inlay Hints** shows inferred binding types in the editor.

Hover over `72pt` to see its value in millimetres, inches and nanometres. An angle such as `90deg` also shows radians and turns. These conversions use the compiler's rounded quantities and leave the source unchanged.

With **Color Decorators** enabled, edit the swatch in `rgb("#12659A")`, `color.rgb("#12659A")` or `spot("Lake Blue", "#12659A")`. The picker edits only the six-digit sRGB appearance. The spot name stays intact. Use a proof to inspect the printed result with an output profile.

### Refactoring and corrections

Use **Go to Symbol in Editor** for the current file or **Go to Symbol in Workspace** to find a declaration in another file. **Find All References** on a PF input or named output group finds PM consumers. **Rename Symbol** checks the proposed edits against the affected modules before returning them to the editor. It uses the latest open buffers as well as unopened sources. Fix errors in affected files before retrying a refused rename.

**Format Document** and **Format Selection** adjust spaces and indentation. The formatter preserves tokens, comments and logical line breaks. It leaves invalid syntax alone. PF indentation always uses spaces. To format on save, set `editor.formatOnSave` in your `[pf]` and `[pm]` settings. If another formatter is active, set `editor.defaultFormatter` to `printarium.printarium` for these languages.

The Problems panel can report several independent errors in one pass. Use **Quick Fix** on a highlighted error to review supported replacements for spelling, argument names, units, missing delimiters and quotes. Check the intended measurement before accepting a unit correction. An ambiguous name may have no suggested replacement.

## PM completions

Save the [sample folding card](../../README.md#your-first-folding-card) as `card.pf`. In a new `Printarium.pm`, insert `pmentry` and `pmexport`, then include the crease by editing the export as follows.

```pm
entry Card "card.pf"
export cards from Card.card
  take art crease
  format pdf
  files group
  map crease layer "Creases"
```

**Trigger Suggest** after `Card.` lists the PF groups. After `take ` it offers categories such as `art`, `marks`, `paths` and `masks`. You can also type a specific mark name. The `pmmap` snippet names a layer. See [project files](projects.md) for more options.

On the group name, **Go to Definition** opens the PF output. Hover to inspect the group's marks, part keys and inks. Suggestions for `take`, `map` and `part` follow the bindings and functions referenced by that group. The server inspects literal names without running the design. Both branches of a condition can contribute hints and computed names may be missing. Plan or build to check a specific selection.

Type `pminput` for an entry with an indented input override. After `=`, suggestions include the PF default or the two Boolean values. After `map crease process `, suggestions include the quoted processing steps for the mark's geometry. The inferred process is listed first. Layer and spot suggestions include the default names and matching values used by other exports. Use `colorant` only for a PlateMaking process.

## Selecting an output

**Select Entry** starts in the proof view for that entry. **Select Export** lists its named exports. Select `cards` and build to inspect the PDF pages as PNG images. **Select View** → **Export files** returns to the selected PDF. The editor asks for a ZIP path when building a subset of regular exports. Plan displays the [file mapping](outputs.md) without publishing anything.

**Select Entry** → **All entries** clears the entry, export and view selections. For an ICC preview, register a profile using `pmprofile`, choose the **softproof** view and enter the profile key. Set `printarium.softproofProfile` to reuse that key.

## Language server

Start `prtm lsp` over standard input and output. The server supports full and incremental document updates, diagnostics, quick fixes, `source.organizeImports`, full semantic tokens, completion, PF signature help, hover information, inlay hints, colors, symbols, references, definitions, rename and formatting. Protocol positions use zero-based line numbers and offsets in UTF-16 code units.

The editor uses semantic tokens for names such as imported modules, record types, variants, parameters and PM groups. Colors depend on the theme. During incomplete edits the server can temporarily close delimiters or use an earlier complete declaration for a query. Diagnostics continue to use the actual source. Keep the server and the extension from the same build for these features.

The server checks callers against unsaved module edits. Go to Definition on an entry argument in PM opens the matching PF input. PM fields share completion and type information with the CLI. Closing the document restores the version on disk. Builds and typesetting run when explicitly requested.

The server picks the deepest workspace folder that contains each file. Files outside the workspace use their own directory.

Project-wide queries scan PF and PM files on demand. They skip links, version control directories, `.prtm`, `node_modules`, `target` and `build`. A snapshot is limited to 1,024 source files, 16 MiB of text and 50,000 directory entries per root. If the snapshot cannot be completed, project-wide rename stops. Open a smaller folder to narrow the search. Symbol lists show up to 4,096 results.

## Neovim

This example uses the [built-in LSP client](https://raw.githubusercontent.com/neovim/neovim/v0.11.5/runtime/doc/lsp.txt) in Neovim 0.11. Add it to init.lua and start the editor from the project root.

```lua
vim.filetype.add({ extension = { pf = "printarium", pm = "printarium" } })
vim.api.nvim_create_autocmd("FileType", {
  pattern = "printarium",
  callback = function()
    vim.lsp.start({
      name = "printarium",
      cmd = { "prtm", "lsp" },
      root_dir = vim.fn.getcwd(),
    })
  end,
})
```

Open [card.pf](../../README.md#your-first-folding-card) and hover over `bifold` to inspect its signature. Jump from `part(stock, front = patches)` to the definition of `stock`. Change `5mm` in `point` to `5deg` to see a unit mismatch. Undo the edit to clear the diagnostic without saving.
