//! A named example stays runnable when an author adds or reorders other snippets.
pub fn example(guide: &str, name: &str) -> String {
    let marker = format!("<!-- example {name} -->");
    let language = name.rsplit_once('.').unwrap().1;
    let guide = guide.replace("\r\n", "\n");
    assert_eq!(guide.matches(&marker).count(), 1, "{marker}");
    let block = guide.split_once(&marker).unwrap().1.trim_start();
    let code = block
        .strip_prefix(&format!("```{language}\n"))
        .and_then(|body| body.split_once("\n```"))
        .unwrap_or_else(|| panic!("missing {language} block for {name}"))
        .0;
    format!("{code}\n")
}
