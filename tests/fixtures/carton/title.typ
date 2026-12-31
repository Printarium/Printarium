// PF supplies the page size. Convert the text parameter to an integer for the formula.
#let pieces = int(sys.inputs.pieces)
#assert(pieces > 0)
#let count = if calc.rem(pieces, 6) == 0 {
  $6 times #(pieces / 6) = #pieces$
} else {
  [#pieces PCS]
}
#let pine = color.spot("Pine Green", rgb("#155444"))
#set text(font: "Libertinus Serif", size: 10pt, fill: cmyk(0%, 0%, 0%, 100%))
#align(left + horizon, stack(
  dir: ttb, spacing: 2mm,
  text(size: 23pt, weight: "bold", fill: pine.tint(100%), sys.inputs.name),
  count,
))
