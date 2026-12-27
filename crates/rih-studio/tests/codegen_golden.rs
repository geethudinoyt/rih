use rih_studio::{DesignBounds, DesignNode};

#[test]
fn codegen_matches_golden_file() {
    let mut root = DesignNode::new("root", "Column");
    root.bounds = Some(DesignBounds {
        x: 0.0,
        y: 0.0,
        width: 10.0,
        height: 5.0,
    });
    let mut child = DesignNode::new("title", "Text");
    child.bounds = Some(DesignBounds {
        x: 1.0,
        y: 2.0,
        width: 3.0,
        height: 4.0,
    });
    root.children.push(child);

    let actual = root.to_rust();
    let expected = include_str!("fixtures/codegen.expected.rs.txt");
    assert_eq!(actual, expected);
}
