# Fonts from Typst

With the `typeset` feature enabled, the build script extracts three faces from the `fonts` collection in [typst-assets 0.15.1](https://crates.io/crates/typst-assets/0.15.1) into `OUT_DIR`. The executable embeds only these three faces for typesetting.

- `LibertinusSerif-Regular.otf`
- `LibertinusSerif-Bold.otf`
- `NewCMMath-Regular.otf`

This directory contains the original upstream [LICENSE](typst-assets/LICENSE) and [NOTICE](typst-assets/NOTICE). The font files come from the dependency at build time.

The upstream [fonts() function](https://github.com/typst/typst-assets/blob/ab9eed7b046c6a29f6cdb8566f4b44fb46a2f57f/src/lib.rs) lists 17 files. The table groups them by the terms in NOTICE. Paths are relative to `files/fonts/`.

| Font files | Count | Upstream terms |
| --- | ---: | --- |
| `LibertinusSerif-*.otf` | 6 | SIL Open Font License 1.1 |
| `NewCMMath-*.otf`, `NewCM10-{Bold,BoldItalic,Italic}.otf` | 6 | GUST Font License 1.0 |
| `NewCM10-Regular.otf` | 1 | GNU GPL 3 or later with the Font Exception and Distribution Exception |
| `DejaVuSansMono*.ttf` | 4 | DejaVu font terms, including the Bitstream Vera and Arev notices |

The `typst_assets::pdf` module lists 14 additional `Foxit*.pfb` files separately from `fonts()`. See the PDFium notice in NOTICE.

Include both original documents when packaging Printarium. After a dependency update, check the embedded faces and their licenses against the version in [Cargo.lock](../Cargo.lock). The terms for `NewCM10-Regular.otf` differ from those for `NewCMMath-Regular.otf`.
