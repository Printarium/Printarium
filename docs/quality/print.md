# Artwork and print reference values

These checks use synthetic samples with controlled swatches, fonts, ICC profiles and page sizes. Coordinates and dimensions are in millimeters. The [preflight guide](../guide/preflight.md) explains the measurements.

## Placement and typesetting

| Sample | Input | Expected result |
| --- | --- | --- |
| [Group opacity](../../tests/artwork.rs) | Two solid patches overlap in a group at 50% opacity | The overlap remains at 50%. Artwork continues across the fold. Transparent edges leave the ink bounds unchanged, while white marks contribute to the bounds |
| [Hangtag](../../tests/fixtures/tag/tag.pf) | Place the [pine tree](../../tests/fixtures/carton/pine.svg) with its 20 × 20 root viewport in a 25 × 25 frame | The tree center is (27.5, 54.5) and the orange dot is at (33.625, 60.625). Translating the viewBox and the shapes together preserves both positions |
| [Fixed-size title](../../tests/fixtures/carton/title.typ) | Set name to PINE and pass 24, 36 and 25 as strings for pieces | The labels read 6 × 4 = 24, 6 × 6 = 36 and 25 PCS. The page measures 58 × 20 to within 0.002 on each axis |
| [Natural size](../../tests/typeset.rs) | Replace PINE with PINE TREE | With Typst 0.15.1 the fragments measure 10.864 × 3.819 and 22.869 × 3.819. Each sheet dimension adds 6 to the corresponding measurement |

The title tests also check embedded fonts and extractable PDF text. Passing FIR and `text(12)` produces FIR and 6 × 2 = 12. An integer passed directly causes a type error. The string `#pagebreak()` prints literally.

The [effective resolution matrix](../../tests/graphics.rs) covers 24 combinations of PNG and JPEG, two placed sizes and six transformations. Each case uses the entire transform from source pixels to the sheet. See [Artwork and typesetting](../pf/graphics.md) for the calculation.

## Separation reference values

The [ten-patch sample](../../tests/fixtures/swatches.pf) uses 20 × 20 patches. Row and column labels give the center coordinates. The table lists nominal plate values at those points. C, M, Y and K are process inks, G is Pine Green and W is Opaque White. Unlisted plates have zero coverage.

| y / x | 10 | 30 | 50 | 70 | 90 |
| --- | --- | --- | --- | --- | --- |
| 30 | C=.8 M=.3 | C=.8 M=.3 K=1 | M=.3 K=1 | K=1 | C=.8 M=.3 G=.6 |
| 10 | G=.5 | G=.9 | W=1 | Bare paper, all zero | Lab(42, −32, 18) |

The second patch in the top row overprints black. The third explicitly clears cyan before overprinting black. Their total CMYK coverage is 210% and 130% respectively. Listing the same ink twice in one tint call produces a diagnostic.

Setting the group opacity to zero in the second patch of the bottom row restores G=.8. The `finish.varnish(last)` step covers only the bottom right patch at full strength. The main print preserves this patch's Lab value. Its varnish coverage goes into a separate mask. The plates view reports missing separation values.

## Individual plates and composite previews

In the [two-ink text test](../../tests/plates.rs), K appears on the black plate. R and the O knocked out of a solid field appear on the Signal Red plate. PF and Typst use the same spot ink name, so the plate list has two entries. The PDF checks cover fonts, tints and page boxes.

The [two-sided sample](../../tests/plates.rs) covers overprint, omitted cyan, explicit zero cyan, knockout, 50% tint and group opacity. The test compares patch centers in an independently rendered PDF and the exported PNG, allowing one quantization level at 50%. Both sides read upright and the varnish mask stays separate.

Read the plate list from `views[0].data.sides` in the JSON result. Each ink has a PDF and a grayscale PNG. Names retain the original spelling. Missing plate values on either side leave the previous review files intact.

## Print conditions and preflight

| Case | Expected result |
| --- | --- |
| Ten-patch sample as plain PDF | Nine measurable points. Peak source CMYK coverage of 210% at (30, 30). No ICC output intent or TAC limit |
| Select PDF/X-4 with a synthetic CMYK profile | The embedded bytes match the profile. Pine Green retains its RGB alternate and Opaque White retains Lab (100, 0, 0) |
| Solid CMYK sample at 210% | The report records the measured peak and leaves the TAC threshold unset |
| A 10 × 10 pixel image at 25.4 × 25.4 | The report includes a raster placement. An unsupported DeviceRGB exchange request fails before publication |
| Damage the selected ICC profile | Keep the previous PDF intact |

The [bleed tests](../../tests/production.rs) compare automatic extension, manual overhang and selective edges. Check `pages[].bleed` and each PDF's TrimBox. Extra page space alone cannot prove that ink reaches the requested distance.

## Color interpretation in photographs

Identical pixels can carry different source ICC profiles. Check the pixels, the source profile and the color space referenced by the PDF image. The [dependency report](upstream.md#typst-replaces-image-icc-profiles) covers images embedded through Typst and the affected versions.

Changing only the destination profile preserves the dimensions, layout and source artwork. In the soft proof tests, the profile digest and simulated pixels change.

## Synthetic regression tests

```sh
cargo test --locked --all-features --test graphics --test typeset --test artwork
cargo test --locked --all-features --test press --test separations --test plates
cargo test --locked --lib -- icc:: output_intent::
```

The [print condition tests](../../tests/press.rs) exercise RGB matrices and bidirectional CMYK lookup tables. The [swatch test](../../tests/separations.rs) independently interprets drawing operations in the output PDF and checks plate values patch by patch.
