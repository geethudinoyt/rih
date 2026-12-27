use rih_studio::{DesignNode, DESIGN_SCHEMA_VERSION};

#[test]
fn v1_fixture_migrates_to_current() {
    let json = include_str!("fixtures/design-v1.json");
    let node = DesignNode::from_json(json).expect("v1 fixture migrates");
    assert_eq!(node.validate(), Ok(()));
    let round_tripped = node.to_json_pretty().expect("serializes");
    assert!(round_tripped.contains("\"schema_version\": 3"));
    assert!(round_tripped.contains("\"save\""));
    // Geometry and text are absent in v1, so they stay absent after migration.
    assert!(!round_tripped.contains("\"bounds\""));
    assert!(!round_tripped.contains("\"text\""));

    let reloaded = DesignNode::from_json(&round_tripped).expect("reloads");
    assert_eq!(reloaded.validate(), Ok(()));
    assert_eq!(DESIGN_SCHEMA_VERSION, 3);
}

#[test]
fn v2_fixture_migrates_to_v3_keeping_bounds() {
    let json = include_str!("fixtures/design-v2.json");
    let node = DesignNode::from_json(json).expect("v2 fixture migrates");
    assert_eq!(node.validate(), Ok(()));
    let save = node.find("save").expect("save node");
    let bounds = save.bounds.expect("v2 bounds survive the migration");
    assert_eq!(
        (bounds.x, bounds.y, bounds.width, bounds.height),
        (12.0, 8.0, 96.0, 32.0)
    );
    assert_eq!(save.text, None, "v2 has no text; migrates to None");

    let round_tripped = node.to_json_pretty().expect("serializes");
    assert!(round_tripped.contains("\"schema_version\": 3"));
    assert!(round_tripped.contains("\"bounds\""));
}

#[test]
fn v3_text_round_trips_and_is_omitted_when_absent() {
    let mut root = DesignNode::new("root", "Column");
    let mut save = DesignNode::new("save", "Button");
    save.text = Some("Save changes".to_string());
    root.children.push(save);

    let json = root.to_json_pretty().expect("serializes");
    assert!(json.contains("\"text\": \"Save changes\""));
    let reloaded = DesignNode::from_json(&json).expect("reloads");
    assert_eq!(
        reloaded.find("save").and_then(|node| node.text.as_deref()),
        Some("Save changes")
    );
    assert_eq!(
        reloaded.find("root").and_then(|node| node.text.as_deref()),
        None
    );
    // Nodes without text do not serialize the field at all.
    assert_eq!(json.matches("\"text\"").count(), 1);
}
