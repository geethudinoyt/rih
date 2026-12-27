//! Compiles the Studio codegen golden output against the `rih` prelude, so the
//! generated source is proven to be valid Rust that builds a runtime widget tree.

mod generated {
    use rih::prelude::*;

    include!("../../rih-studio/tests/fixtures/codegen.expected.rs.txt");

    /// Returns whether the generated tree contains a node with the given id.
    pub fn has_node(root: &dyn Widget, id: &str) -> bool {
        root.id() == id || root.children().iter().any(|child| has_node(&**child, id))
    }
}

#[test]
fn studio_codegen_output_compiles_and_builds_a_widget_tree() {
    let root = generated::build_ui();
    assert_eq!(root.id, "root");
    assert!(generated::has_node(&root, "title"));
    assert_eq!(root.children.len(), 1, "one absolutely positioned child");
}
