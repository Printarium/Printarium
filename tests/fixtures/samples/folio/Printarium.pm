entry Book "main.pf"
typst "inside.typ"
  inputs ["style.typ"]

export reader from Book.reader

export saddle from Book.sheets
  format pdf

export jacket from Book.cover
  take all
  format pdf

export crease from Book.cover
  take crease
