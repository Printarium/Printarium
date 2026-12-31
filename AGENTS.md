# Working on Printarium

Printarium is a Rust project. Its command-line tool, prtm, reads PF files that describe pages, paper parts, artwork and folds. The output backend reads the print conditions. [Your first folding card](README.md#your-first-folding-card) walks through a complete build.

## Finding the relevant code

Run `git status --short --branch` at the repository root. Review unstaged and staged changes separately. Preserve existing edits and untracked files. Reproduce the behavior with the smallest relevant example in the repository before choosing which modules to change.

| Area | Entry points | Reference |
| --- | --- | --- |
| Syntax, types and evaluation | src/syntax.rs, src/check.rs, src/eval.rs | [PF language](docs/pf/language.md), [standard library](docs/pf/standard-library.md) |
| Commands, projects and publishing build outputs | src/cli.rs, src/cli/selection.rs, src/project.rs, src/publish.rs | [CLI](docs/guide/cli.md), [output directories](docs/guide/outputs.md) |
| Creases, bends and assembly | src/form.rs, src/topology.rs, src/pose.rs, src/fit.rs | [Physical structure](docs/pf/physical.md) |
| Artwork, typesetting and separations | src/graphics.rs, src/typeset.rs, src/artwork.rs, src/press.rs | [Graphics](docs/pf/graphics.md), [color](docs/pf/color.md) |
| Grouping and delivery | src/pm.rs, src/delivery.rs, src/delivery/group.rs, src/delivery/plan.rs | [Projects](docs/guide/projects.md), [outputs](docs/guide/outputs.md) |
| Language server and editor support | src/lsp.rs, editors/vscode | [Editor integration](docs/guide/editors.md) |

## Making changes

Follow the [compilation pipeline](docs/engine/architecture.md) to the first stage that has enough information to enforce a rule. Check it there once and reuse the result downstream. For syntax changes, update the formal grammar, diagnostic spans, language server, editor snippets and runnable examples in the documentation together.

The flat and folded representations of a part share the same geometry. Compose packaging shapes and artwork with ordinary PF functions. Shared PF modules belong in the [library](library/README.md). For a new primitive, show what it can express with a valid example and a counterexample.

Write CLI help, diagnostics and report descriptions in English. Preserve paths, colorant names and artwork text as supplied. Machine clients rely on JSON fields and exit codes. Reproduce unexpected dependency behavior with synthetic inputs and document it in [known issues](docs/quality/upstream.md).

## Verification

Use the binary built from the current source to verify CLI behavior. The base build covers standalone PF projects. The full build also covers Typst. See [building from source](docs/engine/build.md) and the [test matrix](docs/quality/testing.md) for commands.

1. Choose inputs and targets that exercise the change and test adjacent boundary cases. Keep shared fixtures in tests/fixtures and write test outputs to temporary directories.
2. On success, read the generated files back and check the relevant dimensions, plates, resources or meshes. On failure, check the error location and exit code, and verify that the previous build remains intact.
3. For documentation changes, check links, API signatures and examples. Record results separately for each operating system and feature set.
4. Summarize the changes, checks performed and any conditions that remain unverified. Before committing, review the staged changes and run `git diff --cached --check`.

## Local materials

Handle artwork, photographs, fonts, ICC profiles and printer specifications locally within the scope the user authorizes. Obtain explicit permission before sharing, publishing or pushing these materials. Preserve hand-edited outputs and use a separate output directory for verification.
