entry Mix "main.pf"

export combined from Mix.labels
  take all
  format pdf
  map kisscut layer "Label cut" spot "KissCut"
  map varnish layer "Spot varnish" spot "SpotUV"

export artwork from Mix.labels
  take art
  format pdf

export rings from Mix.labels
  take kisscut

export base from Mix.labels
  take white

export gloss from Mix.labels
  take varnish

export positions from Mix.labels
  take frames
