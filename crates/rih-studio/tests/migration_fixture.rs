use rih_studio::{DesignNode, DESIGN_SCHEMA_VERSION};

#[test]
fn v1_fixture_migrates_to_v2() {
    let json = include_str!("fixtures/design-v1.json");
    let node = DesignNode::from_json(json).expect("v1 fixture migrates");
    assert_eq!(node.validate(), Ok(()));
    let round_tripped = node.to_json_pretty().expect("serializes");
    assert!(round_tripped.contains("\"schema_version\": 2"));
    assert!(round_tripped.contains("\"save\""));
    // Geometry is absent after migration.
    assert!(!round_tripped.contains("\"bounds\""));

    // Re-loading the migrated document keeps the schema version stable.
    let reloaded = DesignNode::from_json(&round_tripped).expect("reloads");
    assert_eq!(reloaded.validate(), Ok(()));
    assert_eq!(DESIGN_SCHEMA_VERSION, 2);
}
