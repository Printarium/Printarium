/// Reversible path-segment escaping. It never changes an object's design identity.
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.bytes() {
        if c.is_ascii_alphanumeric() || c == b'-' {
            out.push(c as char)
        } else {
            out.push_str(&format!("~{c:02X}"))
        }
    }
    out
}
impl crate::ir::Part {
    pub fn label(&self, index: usize) -> String {
        self.id
            .as_deref()
            .map(escape)
            .unwrap_or_else(|| format!("part-{}", index + 1))
    }
}
