#import "style.typ": folio
#set page(width: 148mm, height: 210mm, margin: 12mm)
#set text(font: "Libertinus Serif", size: 12pt, fill: cmyk(0%,0%,0%,100%))
#for n in range(1, 15) {
  if n > 1 { pagebreak() }
  folio(n)
}
