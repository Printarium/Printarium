#set text(font: "Libertinus Serif", size: 10pt, fill: cmyk(0%,0%,0%,100%))
#place(top + left, dx: 12mm, dy: 8mm)[
  #text(size: 17pt, weight: "bold")[ORIENTEERING]
  #linebreak()
  Field station  /  #sys.inputs.serial
]
#place(top + left, dx: 79mm, dy: 8mm)[
  #text(weight: "bold")[STUB]
  #linebreak()
  #sys.inputs.serial
]
