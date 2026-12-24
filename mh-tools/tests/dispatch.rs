// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

use genai::chat::ToolCall;
use mh_tools::{ToolContext, ToolDetails, execute_streaming};
use serde_json::json;

fn call(id: &str, name: &str, args: serde_json::Value) -> ToolCall {
    ToolCall {
        call_id: id.into(),
        fn_name: name.into(),
        fn_arguments: args,
        thought_signatures: None,
    }
}

#[tokio::test]
async fn runs_parallel_calls_and_returns_edit_diff() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "hello world\n").unwrap();
    std::fs::write(dir.path().join("b.txt"), "old line\n").unwrap();

    let ctx = ToolContext {
        cwd: dir.path().to_path_buf(),
        ..ToolContext::default()
    };

    let c1 = call("c1", "read", json!({ "path": "a.txt" }));
    let c2 = call(
        "c2",
        "edit",
        json!({ "path": "b.txt", "edits": [{ "oldText": "old line", "newText": "new line" }] }),
    );
    let c3 = call("c3", "bash", json!({ "command": "echo streamed" }));

    let mut streamed = String::new();
    let ((r1, d1), (r2, d2), (r3, d3)) = tokio::join!(
        execute_streaming(&c1, &ctx, |_| {}),
        execute_streaming(&c2, &ctx, |_| {}),
        execute_streaming(&c3, &ctx, |chunk| streamed.push_str(chunk)),
    );

    assert!(r1.content.contains("hello world"), "{}", r1.content);
    assert!(d1.is_none());
    assert!(matches!(d2, Some(ToolDetails::Edit(_))), "{d2:?}");
    assert!(r2.content.contains("\"replacements\":1"), "{}", r2.content);
    assert!(streamed.contains("streamed"), "{streamed:?}");
    assert!(r3.content.contains("streamed"), "{}", r3.content);
    assert!(d3.is_none());
}
