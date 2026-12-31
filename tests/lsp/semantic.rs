use super::{json, open, session, uri};

#[test]
fn full_tokens_use_the_advertised_legend_and_follow_unsaved_imports() {
    let dir = tempfile::tempdir().unwrap();
    let module = uri(&dir.path().join("shapes.pf"));
    let card = uri(&dir.path().join("card.pf"));
    let pm = uri(&dir.path().join("Printarium.pm"));
    let full = |id, doc: &str| {
        json!({
            "id":id, "method":"textDocument/semanticTokens/full",
            "params":{"textDocument":{"uri":doc}}
        })
    };
    let replies = session(&[
        json!({"id":0,"method":"initialize","params":{}}),
        open(&module, "type dot(w: Length)"),
        open(&card, "import shapes as s\nx = s.dot(1mm)\nemit label = []"),
        full(1, &card),
        json!({"method":"textDocument/didChange","params":{
            "textDocument":{"uri":module,"version":2},
            "contentChanges":[{"text":"dot(w: Length): Length = w"}]
        }}),
        full(2, &card),
        open(&pm, "entry Card \"card.pf\"\nexport print from Card.label"),
        full(3, &pm),
    ]);
    let result = |id| &replies.iter().find(|r| r["id"] == id).unwrap()["result"];
    let provider = &result(0)["capabilities"]["semanticTokensProvider"];
    assert_eq!(provider["full"], true);
    let roles = |id| {
        let (tokens, tail) = result(id)["data"].as_array().unwrap().as_chunks::<5>();
        assert!(tail.is_empty());
        tokens
            .iter()
            .map(|t| {
                provider["legend"]["tokenTypes"][t[3].as_u64().unwrap() as usize]
                    .as_str()
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        roles(1),
        [
            "namespace",
            "namespace",
            "variable",
            "namespace",
            "struct",
            "property"
        ]
    );
    assert_eq!(
        roles(2),
        [
            "namespace",
            "namespace",
            "variable",
            "namespace",
            "function",
            "property"
        ]
    );
    assert_eq!(
        roles(3),
        [
            "keyword",
            "namespace",
            "keyword",
            "variable",
            "keyword",
            "namespace",
            "property"
        ]
    );
}
