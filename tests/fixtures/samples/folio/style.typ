#let folio(n) = [
  #text(size: 21pt,weight:"bold")[FIELD NOTES]
  #parbreak()
  #text(size: 15pt)[Page #n]
  #v(8mm)
  #for i in range(6) {
    [Observation #n / #i]
    v(4mm)
    line(length:100%,stroke:0.25pt)
    v(4mm)
  }
]
