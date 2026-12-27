# Studio design-tree JSON (prototype)

`rih-studio` can encode and decode its current `DesignNode` tree as compact or pretty-printed JSON:

```rust
let json = root.to_json_pretty()?;
let restored = DesignNode::from_json(&json)?;
```

This is a serialization primitive, not file I/O. Applications choose where and how to store the returned string.

## Version 3 shape (current)

```json
{
  "schema_version": 3,
  "nodes": [
    { "id": "root", "kind": "Column", "parent_index": null, "bounds": { "x": 0.0, "y": 0.0, "width": 960.0, "height": 640.0 } },
    { "id": "toolbar", "kind": "Container", "parent_index": 0 },
    { "id": "save", "kind": "Button", "parent_index": 1, "bounds": { "x": 12.0, "y": 8.0, "width": 96.0, "height": 32.0 }, "text": "Save" }
  ]
}
```

- `bounds` (schema v2+) is optional per node (logical-pixel `x`, `y`, `width`,
  `height`) and is omitted from the output when absent.
- `text` (schema v3+) is optional node label/content (Button label, Text
  content, placeholder, ...) and is omitted when absent. Codegen uses it as
  the widget label; without it, codegen falls back to the node `id`.

## Migration chain

`DesignNode::from_json` accepts every older supported version and migrates it
step by step to the current schema:

| From | To | Change | Migration |
| --- | --- | --- | --- |
| v1 | v2 | optional `bounds` added | field defaults to `None` |
| v2 | v3 | optional `text` added | field defaults to `None` |
| v3 | current | — | — |

Migrations are additive: they never drop or rewrite existing node data. A v1
document loads with every `bounds` and `text` absent; a v2 document keeps its
`bounds` and loads with `text` absent. Fixtures:
`crates/rih-studio/tests/fixtures/design-v1.json` and `design-v2.json`, covered
by `crates/rih-studio/tests/migration_fixture.rs`.

## Compatibility policy

1. **Writers always write the current `schema_version`.** There is no option to
   emit an older version.
2. **Readers accept every version listed in the migration table** and migrate it
   to current before validation.
3. **Newer versions are rejected, never guessed at.** A document with
   `schema_version` greater than the current one returns
   `DesignCodecError::UnsupportedVersion { found, supported }`. Unknown fields
   are rejected by `deny_unknown_fields`. An old binary therefore fails loudly
   on a newer document instead of silently dropping data.
4. **Additive changes keep the version; anything else bumps it.**
   - Adding an *optional* field that defaults to `None`/empty and does not change
     the meaning of existing fields increments `DESIGN_SCHEMA_VERSION` by one and
     adds a migration step (as v2 and v3 did). Old documents remain loadable.
   - Removing/renaming a field, changing its meaning or type, or making an
     optional field required is a breaking change: it also increments the
     version, and the migration must transform data explicitly.
5. **Every bump ships with:** an updated shape in this document, a migration
   step in `DesignDocument::from_json`, a fixture of the previous version under
   `crates/rih-studio/tests/fixtures/`, and a test in
   `tests/migration_fixture.rs` asserting the migrated values.
6. The schema is still a prototype (`0.1.0-alpha.1`): the policy above describes
   the intended compatibility contract and is enforced by the migration tests,
   but `1.0` stability is not promised.

## Structure rules

The flat node list is preorder. The first item is the only root and must have a null parent. Every later item has a zero-based `parent_index` that points to an earlier item on the active ancestor path; a reference to an earlier node whose subtree has already closed is rejected. This preserves sibling order and lets the codec reject missing, forward, non-preorder, cyclic, or multiple-root structures without recursive JSON traversal. IDs must be non-empty and unique; kinds must be non-empty. Unknown fields are rejected.

The codec preserves the design model's `id`, `kind`, optional `bounds`,
optional `text` and parent/child structure. It does not yet persist layout/style
values, assets, bindings, or editor metadata.

Deep-tree encoding and reconstruction are iterative. Tests cover ordered
round-trips, v1 and v2 migration, bounds/text round-trips, invalid versions and
parent references, duplicate IDs, malformed/unknown fields, and a 12,000-node
chain. These tests do not establish durable storage, crash recovery, or
concurrent edits.

## Editor geometry operations

The editor model (`rih_studio::Editor`) can edit a node's bounds with full undo/redo:

- `set_bounds(id, Some(bounds))` sets exact geometry; `set_bounds(id, None)` clears it.
- `resize(id, width, height)` keeps the origin; a node without bounds starts as a zero box at the origin.
- `translate(id, dx, dy)` keeps the size.

Bounds are constrained to finite coordinates and a non-negative size; anything
else returns `DesignMutationError::InvalidBounds` and records no history. The
interactive editor GUI is the `studio_editor` example (`cargo run -p rih
--example studio_editor`): a design tree, an artboard with click-to-select and
drag-to-move, an inspector with steppers, keyboard nudges, live preview and
Export (button or Ctrl+E) which writes `exported_ui.rs` with
`use rih::prelude::*;` plus the generated `build_ui()`.
