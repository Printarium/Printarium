# Known dependency issues

## Typst replaces image ICC profiles

When Typst embeds an RGB photograph in a PDF, certain source ICC profile versions cause the exporter to label the image as sRGB while leaving the pixels unchanged. For sources such as linear RGB, this changes the brightness and color of the picture.

| Item | Scope |
| --- | --- |
| Affected inputs | RGB photos included with Typst's image function in art.typst fragments and documents declared in Printarium.pm |
| [Pinned dependencies](../../Cargo.lock) | Typst and typst-pdf 0.15.1, krilla 0.8.2 |
| Test images | 8-bit PNG and JPEG, exported to PDF 1.7 and 2.0 |
| Upstream reports | [Typst #9205](https://github.com/typst/typst/issues/9205) and [krilla #476](https://github.com/LaurenzV/krilla/issues/476) |

### Placing photographs

Place the photo with [art.raster](../pf/graphics.md#combining-a-photo-with-typeset-text). Use Typst for the text and stack the two layers on the same side of the sheet. If the layout requires an image inside Typst, keep the original and use a color management tool to convert a copy's pixels to sRGB.

To inspect an embedded image, compare its pixels and the color space referenced by the PDF image object.

### Sample results

The test pairs use the same pixels and primaries with either an sRGB or a linear RGB profile. The table groups the results by source ICC version.

| ICC version | Output with the pinned dependencies | Upstream findings |
| --- | --- | --- |
| 2.1, 2.2, 4.0, 4.1, 4.2 | Source ICC preserved | Control samples passed |
| 2.3, 2.4 | Silently relabeled as sRGB | [krilla #477](https://github.com/LaurenzV/krilla/pull/477) fixes [#476](https://github.com/LaurenzV/krilla/issues/476). The pinned release lacks the fix |
| 4.3, 4.4 | Silently relabeled as sRGB | The [revised version check](https://github.com/LaurenzV/krilla/blob/09cd8eb1c527f1b4afbe145e40288f8d59b4529c/crates/krilla/src/configure/version.rs#L67-L78) accepts up to 4.2 for PDF 1.7 and 4.3 for PDF 2.0. |

LittleCMS converts linear RGB gray (128, 128, 128) to sRGB (188, 188, 188). Relabeling the original pixels makes the PDF display sRGB (128, 128, 128). The equivalent sRGB source patch showed no visible difference.

### Why the profile changes

Typst [passes the source ICC to the PDF backend](https://github.com/typst/typst/blob/v0.15.1/crates/typst-pdf/src/image.rs#L148-L192). In krilla 0.8.2, the [version check](https://github.com/LaurenzV/krilla/blob/3ffdf0588cf98050aad6edba51ca70162e1fb5b5/crates/krilla/src/configure/version.rs#L75-L83) compares the major and minor numbers separately and incorrectly rejects 2.3 and 2.4.

The [image writer](https://github.com/LaurenzV/krilla/blob/3ffdf0588cf98050aad6edba51ca70162e1fb5b5/crates/krilla/src/graphics/image.rs#L371-L414) falls back to the default color space. Typst's [`no_device_cs` setting](https://github.com/typst/typst/blob/v0.15.1/crates/typst-pdf/src/convert.rs#L54-L61) makes that space sRGB for RGB images.

[Typst 0.15.1](https://github.com/typst/typst/blob/v0.15.1/Cargo.lock#L1486-L1489) uses krilla 0.8.2. On 2026-12-28, the [Typst development branch](https://github.com/typst/typst/blob/main/Cargo.toml) referenced revision 09cd8eb1, which contains the version comparison fix. The test results above apply to the pinned dependencies.

ICC 4.3 exceeds the supported version for PDF 1.7. The separate issue in [Typst #9205](https://github.com/typst/typst/issues/9205) concerns the silent relabeling that occurs when a profile exceeds this limit.

### Reproducing the issue

The [PDF inspection test](../../tests/artwork.rs) compares ICC 4.2 and 4.3, checks decoded PNG pixels and JPEG streams, and verifies the preflight status of nested images.

```sh
cargo test --locked --all-features --test artwork typeset_bitmaps
```

For an independent reproduction, use the two synthetic PNGs from the Typst issue. Save its example as minimal.typ and run the standalone Typst CLI.

```sh
typst compile minimal.typ minimal.pdf
typst compile --pdf-standard 2.0 minimal.typ minimal-2.pdf
```

In both PDFs, follow each image XObject's ColorSpace entry to the ICCBased stream. Compare the profiles and calculate the sample colors using the referenced profiles. A JPEG APP2 marker describes the source file. The PDF renderer uses the color space referenced by the image object.
