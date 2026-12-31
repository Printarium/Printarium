//! ISO 19593 processing-step names, shared with the PM editor.
pub(crate) const PROCESS_NAMES: &[&str] = &[
    "Structural.Cutting",
    "Structural.Creasing",
    "Structural.Gluing",
    "Structural.Folding",
    "Structural.Perforating",
    "Structural.Drilling",
    "Structural.PartialCutting",
    "Structural.ReversePartialCutting",
    "Structural.ReverseCreasing",
    "Structural.CuttingCreasing",
    "Structural.ReverseCuttingCreasing",
    "Structural.PartialCuttingCreasing",
    "Structural.ReversePartialCuttingCreasing",
    "Structural.FoilStamping",
    "Structural.ColdFoilStamping",
    "Structural.Embossing",
    "Structural.Debossing",
    "Structural.Bleed",
    "Structural.VarnishFree",
    "Structural.InkFree",
    "Structural.InkVarnishFree",
    "Structural.Punching",
    "Structural.Stapling",
    "Positions.Hologram",
    "Positions.Barcode",
    "Positions.ContentArea",
    "Positions.CodingMarking",
    "Positions.Imprinting",
    "Positions.StationInfo",
    "Positions.PlateStamping",
    "Positions.OverstepArea",
    "PlateMaking.Cutting",
    "PlateMaking.Bleed",
    "PlateMaking.NoMark",
    "White",
    "Varnish",
    "Primer",
    "Braille",
    "Dimensions",
    "Legend",
];

pub(crate) fn process_matches(key: &str, recipe: &str, tool: bool) -> bool {
    let line = matches!(
        key,
        "PlateMaking.Cutting"
            | "Structural.Cutting"
            | "Structural.Creasing"
            | "Structural.ReverseCreasing"
            | "Structural.CuttingCreasing"
            | "Structural.ReverseCuttingCreasing"
            | "Structural.PartialCutting"
            | "Structural.ReversePartialCutting"
            | "Structural.PartialCuttingCreasing"
            | "Structural.ReversePartialCuttingCreasing"
            | "Structural.Perforating"
            | "Structural.Folding"
    );
    !((line && !tool)
        || (tool && matches!(key, "Varnish" | "White" | "Primer" | "Structural.Gluing"))
        || (recipe == "qr" && !key.starts_with("Positions."))
        || (tool && key.starts_with("Positions.")))
}

pub(crate) fn path_label(recipe: &str) -> &str {
    match recipe {
        "cut" => "Cut",
        "crease" => "Crease",
        _ => recipe,
    }
}

pub(crate) fn technical_spot<'a>(recipe: &str, label: &'a str) -> &'a str {
    if recipe == "cut" { "CutContour" } else { label }
}

pub(crate) fn inferred(recipe: &str, ink: Option<&str>) -> Option<&'static str> {
    Some(match recipe {
        "cut" | "slit" => "Structural.Cutting",
        "crease" => "Structural.Creasing",
        "fold" => "Structural.Folding",
        "perforate" | "perforation" | "perf" => "Structural.Perforating",
        "kisscut" | "kiss-cut" => "Structural.PartialCutting",
        "glue" => "Structural.Gluing",
        "foil" => "Structural.FoilStamping",
        "emboss" => "Structural.Embossing",
        "deboss" => "Structural.Debossing",
        "varnish" => "Varnish",
        "primer" => "Primer",
        "white" => "White",
        "ink" if ink.is_some_and(|k| k.eq_ignore_ascii_case("white")) => "White",
        "qr" => "Positions.CodingMarking",
        _ => return None,
    })
}
