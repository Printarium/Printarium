# PF language reference

Use a PF file to describe pages and pieces of material. A `Graphic` can be a page on its own or a layer in another drawing. A `Part` combines a flat shape, folds, two sides of artwork, marks and checks. [Printarium.pm](../guide/projects.md) selects the entries and groups to export.

[File structure](#entry-points-and-modules) · [Imports](#imports) · [Output groups](#output-groups) · [Inputs](#entry-inputs) · [Arrays](#slices-and-order) · [Functions](#functions-and-scope) · [Types](#types) · [Operators](#operators) · [Checks](#when-checks-run) · [Formal grammar](grammar.lark)

## Files and names

### Entry points and modules

Save this example as `dot.pf` and run `prtm build dot.pf`. The page measures 80 × 50 mm and has a black disk at its center.

```pf
dot = fill(disk(point(40mm, 25mm), 8mm), color.black())
emit page = [frame(size(80mm, 50mm), [dot])]
```

For a page with a die, folds or finishing marks, start with a [blank and add artwork](#composing-a-part). See [Your first folding card](../../README.md#your-first-folding-card) for a complete design.

Write declarations in the following order. Only the last row is required in an entry.

| Order | Declaration | Purpose |
| --- | --- | --- |
| 1 | `import marks` | Make public names available under `marks` |
| 2 | `input count: Int = 4` | Give the entry a value PM can override |
| 3 | `type Label(title: Text, width: Length)` or `double(n: Int): Int = n * 2` | Define types and functions in any order |
| 4 | `copies = double(count)` or `require count > 0, "Expected a positive count"` | Name values and check requirements |
| 5 | `emit pages = drawings` | Send an array to an output group |

A module contains imports, types and functions. Names starting with `_` are private to the module. The [standard library](standard-library.md) is always in scope. Each entry loads a module once. Imports must be acyclic.

### Imports

Write imports at the top of the file. Use dotted names without quotes or the `.pf` extension. An `import` binds the last component of the name. Add `as` to choose another local name. Use `from … import …` to select modules in a folder or public functions, types and variants in a module. List each name explicitly. PF rejects wildcard imports.

To call `g.circle(...)` from a local module named `geometry.pf`, write `import geometry as g`. Keep quoted paths for artwork and PM entries.

| Declaration | Available in this file |
| --- | --- |
| `import geometry` | `geometry.rect` from `geometry.pf` beside this file |
| `import tools.marks` | `marks` from `tools/marks.pf` |
| `import tools.marks as m, geometry as g` | `m` and `g` |
| `from geometry import rect as rectangle, circle` | `rectangle` and `circle` as direct calls |
| `from .. import geometry as g` | `g` from `../geometry.pf` |
| `from ..carton import ornament as motif` | `motif` from `../carton/ornament.pf` |
| `from std.layout import align` | `align.fit` and the other public members of the [bundled module](../../library/layout/align.pf) |
| `from std.layout.align import fit` | `fit` as a direct call |

Local names resolve from the importing file’s directory and stay within the [project root](../guide/projects.md#path-resolution). After `from`, one leading dot selects that directory, two select its parent and each extra dot moves up one more level. Only a leading `std` without a relative prefix selects the [bundled library](../../library/README.md). For a local `std.pf`, write `from . import std`.

Each component must be a PF [identifier](#source-text). Rename modules or folders containing spaces, hyphens or other unsupported characters before importing them. PM entries and artwork still use quoted paths. Folders need no initializer file. If `tools.pf` and `tools/` both exist, `from tools import marks` looks for a public name in `tools.pf`. Use `import tools.marks` to select the file in the folder.

Imported names are visible only in the importing file. To use the same declaration in another file, import it from the original module. Choose distinct aliases when two modules provide the same name.

Parentheses let you list names across lines. Save this as `proof.pf` and run `prtm build proof.pf`. The first 50 × 30 mm page centers the 10 mm disk at its original size. The second enlarges it to 30 mm.

```pf
from std.layout.align import (
  center,
  fit as enlarge,
)

mark = frame(size(10mm, 10mm), [fill(disk(point(5mm, 5mm), 5mm), color.black())])
trim = size(50mm, 30mm)
origin = point(0mm, 0mm)
emit proof = [
  frame(trim, [center(mark, origin, trim)])
  frame(trim, [enlarge(mark, origin, trim)])
]
```

### Output groups

An entry ends with one or more `emit` lines. Each expression must produce a nonempty array of one type, either `[Graphic]` or `[Part]`. A single unnamed group takes the entry filename without its extension. Give every group a unique name when emitting several.

Save this as `set.pf` and run `prtm build set.pf --json`. The `reader` group contains two pages, including a blank reverse. The `cards` group contains two physical copies. Both copies reuse the same drawing.

```pf
trim = size(80mm, 50mm)
dot = fill(disk(point(40mm, 25mm), 8mm), color.black())
page = frame(trim, [dot])
card = part(flat(trim), front = [page.layer])
cards = repeat(card, 2)

emit reader = [page, frame(trim, [])]
emit cards = cards
```

Groups and their contents keep their source order. The name on the left of `emit cards = cards` identifies the group in PM. The value on the right comes from a local binding. By default, graphic pages share one file per group and each physical part has its own artwork file. An empty reverse on a part can be omitted. An explicit blank graphic keeps its page position. See [export settings](../guide/projects.md).

### Entry inputs

An `input` declares a scalar type and a literal default. Choose `Bool`, `Text`, `Int`, `Real`, `Length` or `Angle`. Inputs are visible in the entry. Pass them to functions as arguments. Keep file paths as string literals in the PF source.

Save this entry as `grid.pf` and run `prtm build grid.pf`. The default grid measures 40 × 30 mm. Six of the twelve cells carry a dot.

```pf
input cols: Int = 4
input rows: Int = 3

require cols > 0 and rows > 0, "Grid dimensions must be positive"
cells = for i in 0..cols * rows
  x = i % cols
  y = i / cols
  if (x + y) % 2 == 0
    c = point(5mm + x * 10mm, 5mm + y * 10mm)
    [fill(disk(c, 2mm), color.black())]
  else
    []
emit grid = [frame(size(cols * 10mm, rows * 10mm), concat(cells))]
```

Save this project as `Printarium.pm` beside `grid.pf`. Run `prtm build --out cards` in that directory. The second export measures 60 × 30 mm and has nine dots. An override such as `cols = 6mm` fails type checking because `cols` takes an integer.

```pm
entry Card "grid.pf"
entry Wide "grid.pf"
  cols = 6

export regular from Card.grid
export wide from Wide.grid
```

### Slices and order

An array has one element type. Index from zero with an `Int`. A slice includes the lower bound and stops before the upper bound. Omitted bounds default to zero and the array length. Both bounds must satisfy `0 <= start <= end <= len(xs)`.

| Expression | Result for `xs = [1, 2, 3, 4]` |
| --- | --- |
| `xs[1]` | `2` |
| `xs[1..3]` | `[2, 3]` |
| `xs[..1] + reverse(xs[1..])` | `[1, 4, 3, 2]` |
| `repeat(xs[0], 2)` | `[1, 1]` |
| `xs[..]` | All four elements |
| `xs[2..2]` | Empty array |
| `xs[3..2]` | Invalid bounds |

A tuple can hold several types. Select a position with an integer literal. For `page = (80mm, 50mm)`, `page[0]` is `80mm`. Slicing applies only to arrays.

### Array loops

`for` evaluates its source once and produces one value per iteration. The source is an array or an integer range. `0..3` visits 0, 1 and 2 in that order. A range is empty if its upper bound is less than or equal to its lower bound. The checker examines the body even for an empty range.

Nested loops produce nested arrays. Use `concat` to flatten one level. In the grid example, each iteration contributes either a one-element array or an empty one. This lets a branch omit a cell while keeping the result type `[Layer]`.

```pf
positions(): [Point] =
  rows = for y in 0..2
    for x in 0..3
      point(x * 10mm, y * 10mm)
  concat(rows)

total(widths: [Length]): Length =
  fold sum = 0mm for w in widths
    sum + w
```

`positions()` returns six points in row order. `fold` starts with a seed and produces one final value. Each iteration sees the previous state and returns its replacement of the same type. `total([2mm, 3mm])` gives `5mm` and `total([])` gives the seed `0mm`.

### Functions and scope

Declare the type of each parameter and the result. Supply positional arguments first, then named ones such as `mark = "crease"` in `paper.join(0, 1, 90deg, mark = "crease")`. Supply each argument at most once. Trailing parameters may have defaults. A default is checked outside the function body, without access to parameters.

A binding is immutable and visible from the next line through the end of its enclosing block. Names in scope cannot be rebound. A function sees its parameters and local bindings. Functions call one another by name, directly or through a module alias. Recursive calls, including indirect cycles, are rejected.

### Conditions and returns

A function gives its value on the same line after `=` or on the last line of an indented block. An `if` takes a `Bool` and requires both branches. They must produce the same type. Only the selected branch runs. Place `if`, `match`, `for` and `fold` after `=` or as the result of a block. To use one inside a call or array, bind its result first.

Save this module as `marks.pf`. The function places a disk at the center of either panel of a card.

```pf
mark(panel: Size, right: Bool = true): Layer =
  center = point(panel.w / 2, panel.h / 2)
  dot = fill(disk(center, 4mm), color.black())
  if right
    draw.transform(dot, (1.0, 0.0, 0.0, 1.0, panel.w, 0mm))
  else
    dot
```

Save the entry as `fold.pf` beside the module. Run `prtm build fold.pf`. The crease is at x = 40 mm. The disk is centered at (60, 25) mm. Set `right = false` to move it to (20, 25) mm.

```pf
import marks

panel = size(40mm, 50mm)
dot = marks.mark(panel, right = true)
emit card = [part(bifold(panel), front = [dot])]
```

### Source text

PF files use UTF-8, optionally with a byte order mark at the start. Line endings may be LF or CRLF. Two slashes (`//`) start a comment that runs to the end of the line. Outside parentheses and brackets, a newline ends a statement. Indent blocks with spaces and align all lines at the same level. Blank lines and comments do not change indentation.

Inside parentheses and brackets, separate items with commas or put each on its own line. A trailing comma is allowed. To continue arithmetic across lines, put the operator at the end of the first line. A line beginning with `-` after a complete item starts a negative item.

Identifiers match `[A-Za-z_][A-Za-z0-9_]*` and are case-sensitive. The reserved words are `import`, `from`, `as`, `input`, `type`, `match`, `fold`, `for`, `in`, `emit`, `require`, `if`, `else`, `true`, `false`, `not`, `and` and `or`. A qualified function such as `form.fold` can use a reserved word after the dot.

Double-quoted strings accept five escapes, `\"`, `\\`, `\n`, `\r` and `\t`. PF preserves the Unicode character sequence without interpolation or normalization. Use `+` to concatenate strings and `text` to convert a number or Boolean to text.

## Values and operations

### Types

| Type | Representation |
| --- | --- |
| `Bool` | `true` or `false` |
| `Text` | Double-quoted text such as `"cover"` |
| `Int` | An arbitrary-precision decimal integer such as `24` |
| `Real` | A finite binary64 number. Use a decimal point or exponent, as in `24.0` or `2.4e1`. Negative zero becomes zero |
| `Length` | A number with an `mm` or `pt` suffix, stored as a signed 64-bit count of nanometers |
| `Angle` | A number with a `deg` suffix, stored as a signed 64-bit count of microdegrees |
| `[T]` | An array with element type T and variable length |
| `(A, B, …)` | A tuple of at least two items, with a fixed type at each position |

Use digits on both sides of a decimal point. The integer part has no leading zero except for zero itself. Attach a unit directly to the number. `point(10mm, 15mm)` has type `Point` with fields `x` and `y`. `size(40mm, 50mm)` has type `Size` with fields `w` and `h`. Both accept a pair of lengths where the corresponding type is expected. A value of type `Point` cannot be passed as a `Size`. See [type aliases](standard-library.md#type-aliases) for regions, transforms and poses.

### Records, variants and type parameters

A record has a fixed set of named fields. Call the type name to build it. The declaration gives the type its identity, so two declarations with identical fields are separate types.

A choice type lists its variants with `|`. Use the variant name alone when it carries no data. `match` covers each variant exactly once. A pattern binds its payload for that arm, with `_` to ignore a value. All arms must give the same result type.

```pf
type Label[T](title: Text, content: T)
type Shape = Plain | Round(Length)

get[T](label: Label[T]): T = label.content

badge(shape: Shape): Region =
  match shape
    Plain => rect(point(5mm, 5mm), size(20mm, 20mm))
    Round(r) => disk(point(15mm, 15mm), r)

label = Label("Sample", Round(10mm))
dot = fill(badge(get(label)), color.black())
emit badge = [frame(size(30mm, 30mm), [dot])]
```

Here `T` stands for the type of the content. PF infers `Label[Shape]` from the arguments to `Label`. A generic function is checked once for all permitted types. To build a record or select a variant from another module, qualify its constructor with the module alias.

### Composing a part

`part` takes a [blank](physical.md) and optional arrays. The blank supplies the material contours and folds.

| Argument | Element type | Meaning |
| --- | --- | --- |
| `front`, `reverse` | `Layer` | Artwork in drawing order, as read from that side |
| `marks` | `Step` | [Paths, coverage and coding](production.md) attached to the material |
| `placed` | `Placement` | Copies of a tile with artwork and marks kept together |
| `checks` | `Check` | Requirements on the printed surface or folded assembly |

Use `paper.add` to append artwork, marks and checks to an existing part. The last layer draws on top. Each occurrence of a part creates an instance. Use `instance("insert", card)` to give an instance a stable ID for a PM selector or a contact with another part. Assign IDs after creating copies. A part ID must be unique across the entry. Mark IDs are local to one part.

| Emission | IDs for anonymous parts |
| --- | --- |
| `emit [card]` in `sample.pf` | No part ID. The output reports `sample-001` as a page label |
| `emit insert = [card]` | `insert` |
| `emit cards = [card, card]` | `cards-001`, `cards-002` |

Use explicit IDs for any references that must survive a change in the order of the array. A generated page label for an anonymous part in an unnamed group cannot be used as a PM `part` selector.

### Units and rounding

One millimeter is 1,000,000 nm, 72 pt is 25.4 mm and one degree is 1,000,000 microdegrees. PF converts each unit literal from its exact decimal value. It rounds the result of each operation to the nearest whole nanometer or microdegree. A tie goes to the even integer.

| Expression | Result | Calculation |
| --- | --- | --- |
| `72pt` | 25,400,000 nm | One conversion |
| `1pt * 72` | 25,400,016 nm | Round 1 pt to 352,778 nm before multiplying by 72 |

Scaling uses the integer count of base units and the exact scalar value. For a `Real`, that scalar is its stored binary value. Division by zero, nonfinite results and quantities outside the representable range are evaluation errors.

### Operators

The table runs from highest to lowest precedence. Postfix operations and binary arithmetic associate to the left. Unary operators associate to the right. Use each comparison level once per expression. Write a range test as `0mm <= x and x <= width`.

| Operation | Rule |
| --- | --- |
| Calls, fields, indices, slices | Read fields with a dot, as in `page.size` |
| `-x`, `not p` | Negate a number or quantity, or invert a Boolean |
| `* / %` | Multiply or divide. Remainder takes two integers |
| `+ -` | Add or subtract numbers or quantities of the same type. Addition also concatenates two strings or two arrays of the same type |
| `< <= > >=` | Compare numbers or quantities of the same type |
| `== !=` | Compare two numbers or quantities of the same type, two strings, two Booleans, two points or two sizes |
| `and` | A false left operand skips the right operand |
| `or` | A true left operand skips the right operand |

Integer division truncates toward zero. The remainder satisfies `a = (a / b) * b + a % b`. For −7 divided by 2, the quotient is −3 and the remainder is −1. Use `math.real` to convert an integer before combining it with a `Real`.

Multiplying or dividing a length or angle by an `Int` or `Real` preserves the unit. Multiplication accepts the scalar on either side. Dividing two quantities of the same dimension gives a `Real`. For example, `12mm / 8mm` gives `1.5`.

## When checks run

### Static checking

`prtm check` reads the entry and all reachable modules, including unused functions. It checks names, calls, types and tuple indices. An empty array can take its element type from a parameter, a result type or another array in a concatenation. In `xs = []` and `len([])`, the element type is unknown. Both fail type checking.

### Evaluation

Bindings, arguments and array elements are evaluated in source order. Each executed binding evaluates its right-hand side even if the value is unused. A false `require` stops evaluation at its test and reports the quoted message. Array indices and slices are checked here. `emit []` fails because a group must have at least one item.

### Resources and output

`art.pages` opens a document to count pages. Reading page metrics or drawing a layer resolves the selected page. The output checks flat geometry and ink definitions. Model generation also checks loop closure and assembly in space. See the [compiler architecture](../engine/architecture.md) and [test matrix](../quality/testing.md).

## Computational model

PF has immutable values, direct calls, finite iterations and arbitrary-precision integers. Calls and type definitions must be acyclic. Programs can read declared resources through the standard library. They have no direct access to the clock, environment variables, external processes or network.

The evaluator budgets one million steps, 512 nested evaluations and 64 MiB of allocations per entry. Each loop iteration counts toward the budget. Prefer `fold` when you need only an accumulated value and `for` when you need an array.
