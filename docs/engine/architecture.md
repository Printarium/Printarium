# How Printarium compiles a design

A PF file is a standalone design. A PM file names entries, their resources and the exports to build. With no path, prtm opens Printarium.pm in the working directory. Check examines the selected declarations and PF sources. Build evaluates the selected entries.

```text
Printarium.pm → entries, inputs, Typst resources, profiles and exports
                        ↓
Editor buffers → load PF modules → parse and type-check → lsp, check
                        ↓
        evaluate inputs, loops and functions → ordered groups of graphics or parts
                        ├─ review view → proof, plates, artwork or model
                        └─ project each export → select and encode pages
                                                  ↓
                                       verify files and publish
```

## Entry points and static analysis

| Source | Input | Result |
| --- | --- | --- |
| [CLI](../../src/cli.rs), [selection](../../src/cli/selection.rs) | Arguments and project | Selected entries, view or exports, output directory and owner |
| [PM](../../src/pm.rs), [project](../../src/project.rs) | Project declarations | Root, input bindings, resources, export requests and source locations |
| [loader](../../src/loader.rs), [syntax](../../src/syntax.rs) | PF files and imports | Syntax trees with source positions, shared modules and dependency order |
| [check](../../src/check.rs) | Modules, function signatures and local bindings | Name, type, unit and path checks |
| [eval](../../src/eval.rs) | A checked entry and resource requests | Parts, layers, production steps, checks and a record of inputs |

The [language server](../../src/lsp.rs) overlays unsaved edits on files from disk. It shares the module graph, PF signatures and PM field roles with the compiler. [Diagnostic kinds](../../src/diagnostic.rs) guide recovery and quick fixes independently of message wording. The extension reads entry keys from `prtm check --json` and shows the [plan](../guide/cli.md) on request. Edits alone never publish files.

## Computation and reuse

A build evaluates each selected entry once. Its exports share the [design](ir.md) and resource cache. Automatic export names become available after evaluation. Entries can share PDF and Typst sources. Variable binding and PDF readback use a single parsed [record](../../src/variable.rs) per command.

The material groups of all emits form one assembly. Graphic pages skip tooling and assembly. Contacts resolve by part name. [Step references](../pf/production.md) resolve within one instance after composition, so a check can refer to a step added later.

Consider a card that produces both a proof and a model. A title in a fixed frame can remain a resource request until the artwork is rendered. If the sheet width depends on the title's natural width, evaluation needs the text metrics even for a dieline alone.

| Change | Observable effect |
| --- | --- |
| Move a title inside a fixed frame | Text moves in the proof and textures. The cut lines stay in place |
| Edit text used to size the sheet | A change in text metrics can affect both dieline and artwork |
| Change the current fold angle | The model and assembly checks change. The flat layout and artwork stay the same |
| Add a finish step | Coverage files and the step plan can change. The main print keeps its drawing order |
| Change the design angle, thickness or inside radius | The material region may change. A fixed dieline keeps the supplied contours |
| Change the destination ICC profile | Relevant print files, simulation results or preflight findings can change. The PF design stays the same |

## Flat and folded geometry

[Material construction](../../src/form.rs) derives the flat material region from design faces and joints. [Topology](../../src/topology.rs) identifies outer edges, shared edges, holes, slits and fold axes. Both the dieline and the folded model use these results.

The [artwork backend](../../src/artwork.rs) handles side orientation, layers and clipping. PDF preserves supported vectors, text and images. Separations use explicit ink values. When an atlas or model needs pixels, Hayro rasterizes the artwork in memory with the dielines omitted.

The [pose solver](../../src/pose.rs) propagates transforms along fold axes and checks cylindrical tangency and loop closure. The [mesher](../../src/mesh.rs) approximates curves within 0.005 mm. Shared edges use common endpoints, while each bank of a slit has its own vertices. A [full assembly export](../../src/delivery/geometry.rs) reuses the mesh from fit checks. A subgroup remaps contacts and runs its own collision and budget checks.

## Typesetting worker

The [Typst worker](../../src/typeset_job.rs) receives a snapshot of declared files and an ordered set of fonts. A single layout produces both the artwork and the metrics for a one-page fragment. Project documents become in-memory PDFs and follow the same page selection and resource checks as external PDFs.

Each request and response is limited to 64 MiB, with a wait of up to 15 seconds per request. The [worker memory budget](../../src/typeset_job/limits.rs) is 1536 MiB. Windows limits committed process memory and Linux limits virtual address space. On macOS the worker samples peak resident memory every 10 ms and exits if it exceeds the budget. The host reads project files and fonts. Typst accesses the supplied inputs through a restricted file interface.

## Print conditions and publication

The [delivery planner](../../src/delivery.rs) reads an immutable `DesignView` and the requested exports. An entry with no project exports gets default artwork and technical files. Each explicit export selects an emitted group. A part, side or mark may contribute to many files or none. A path name never decides which geometry to draw. The [group planner](../../src/delivery/group.rs) combines compatible layers within a page, retaining the binding of each selected mark. File naming happens after grouping. A review can also render the final PDF with `--view proof --export NAME`.

The [print backend](../../src/press.rs) provides ICC handling and softproof simulation. The [PDF writer](../../src/delivery/pdf.rs) checks page geometry, joins page trees and shares identical streams and verifies variable symbols against the selected record. The [processing-step writer](../../src/delivery/steps.rs) reuses dieline paths and coverage cells on the selected physical side. The [PDF/X-4 writer](../../src/output_intent/pdfx4.rs) assigns the output intent and identity once per assembled file. Both read the final resources back before publication.

The [plan](../../src/delivery/plan.rs) keeps each file's path, metadata, declaration order and content together. A missing record can leave a planned file pending. Proofs and publication require complete files. The [publisher](../../src/publish.rs) checks naming collisions, input overlap and manual edits against a private snapshot before staging a directory or ZIP. `--plan` returns the proposed changes without publishing. See [build outputs](../guide/outputs.md).
