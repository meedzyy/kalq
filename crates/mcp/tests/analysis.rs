#[test]
fn analysis_tools_are_discoverable_including_read_only() {
    for read_only in [false, true] {
        let tools = kalq_mcp::tool_defs(read_only);
        for op in [
            "forecast",
            "trend",
            "column_profile_deep",
            "decompose",
            "anomalies",
            "goal_seek",
            "data_table_1d",
            "data_table_2d",
            "tornado",
            "key_drivers",
        ] {
            let name = format!("kalq_{op}");
            let tool = tools
                .iter()
                .find(|t| t["name"] == name)
                .unwrap_or_else(|| panic!("missing {name}"));
            assert_eq!(tool["inputSchema"]["type"], "object");
        }
    }
}

#[test]
fn clean_tool_advertises_safe_actions_in_read_only() {
    let ro = kalq_mcp::tool_defs(true);
    let clean_ro = ro.iter().find(|t| t["name"] == "kalq_clean").unwrap();
    let actions = clean_ro["inputSchema"]["properties"]["action"]["enum"]
        .as_array()
        .unwrap();
    assert!(actions.contains(&serde_json::json!("profile")));
    assert!(!actions.contains(&serde_json::json!("save")));
    assert!(!actions.contains(&serde_json::json!("delete")));

    let rw = kalq_mcp::tool_defs(false);
    let clean_rw = rw.iter().find(|t| t["name"] == "kalq_clean").unwrap();
    let rw_actions = clean_rw["inputSchema"]["properties"]["action"]["enum"]
        .as_array()
        .unwrap();
    assert!(rw_actions.contains(&serde_json::json!("save")));
}
