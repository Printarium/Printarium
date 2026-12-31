# Rust coding conventions

Validate each constraint at the first point where all the necessary information is available. Carry that guarantee forward through types or verified intermediate values.

## Where to validate

| Component | Responsibility |
| --- | --- |
| CLI, project and loader | Entry selection, option combinations and path scope |
| Parser and type checker | Source positions, identifiers, signatures, argument types and units |
| PM parser | Declaration scopes, values and export references |
| Evaluator | Bounds, overflow and constructor requirements that depend on runtime values |
| Part composition | Unique instance names, local step references, operation order and contact targets |
| Material and topology | Faces, adjacency, fold axes, shared edges and slits |
| Export plan | Content selection, layer mappings, page order and output names |
| Output backend | Assets in use, format capabilities, color semantics and assembly constraints |
| Publisher | File readback, digests, concurrent access and protection of manual edits |

For an image in a fixed frame, static analysis can check the path syntax alone. Rendering the artwork requires the image bytes. If the program uses the natural image width to size the sheet, evaluation reads the image earlier.

Files on disk, editor buffers and worker messages are separate input boundaries. Recheck affected constraints when content changes or crosses a format boundary. Apply defaults to omitted optional parameters. Report the object, location and reason for each input error.

## Data and interfaces

- Use enums for mutually exclusive states. Use typed values internally and name quantities with their units. JSON belongs at input, protocol and reporting boundaries.
- Share a common rule or an expensive computation. Keep similar operations in separate modules when they evolve independently. Comments explain the reason for a constraint, approximation or processing order.
- When replacing an interface, migrate its callers, tests and documentation together. Check optional features, platform branches and editor entry points before removing the old signatures and forwarding code.
- Prefer PF functions for common carton styles, imposition and patterns. A proposal for a language primitive should include an input and expected result that demonstrate the gap in the existing language.

## Writing and diagnostics

Write help, terminal messages, language server diagnostics and report descriptions in English. Identify the object and the cause directly. Preserve paths and names supplied by the user. Automation relies on stable status codes, fields and check identifiers.

Use headings that describe what the reader wants to do. Give commands and runnable examples their own code blocks. Use tables to compare parameters or values and short paragraphs to explain conditions and outcomes.

## Verification

Reproduce the original problem, then select relevant input combinations from the [test matrix](../quality/testing.md). When moving a check, verify the first operation that fails and the operations that can still run.

Compare output files for identical inputs. Use digests for reproducible encodings and the relevant units and tolerances for geometric and color results. See the [contribution guide](../../CONTRIBUTING.md) for details.
