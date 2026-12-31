// Leave room for glyphs that extend beyond the line box.
#let label(name) = pad(0.5mm, text(
  font: "Libertinus Serif", size: 12pt, weight: "bold",
  top-edge: "bounds", bottom-edge: "bounds", name,
))
