# Studio design-tree JSON (prototype)

`rih-studio` can encode and decode its current `DesignNode` tree as compact or pretty-printed JSON:

```rust
let json = root.to_json_pretty()?;
let restored = DesignNode::from_json(&json)?;
```

This is a serialization primitive, not file I/O. Applications choose where and how to store the returned string.

## Version 2 shape (current)

```json
{
  "schema_version": 2,
  "nodes": [
    { "id": "root", "kind": "Column", "parent_index": null, "bounds": { "x": 0.0, "y": 0.0, "width": 960.0, "height": 640.0 } },
    { "id": "toolbar", "kind": "Container", "parent_index": 0 },
    { "id": "save", "kind": "Button", "parent_index": 1, "bounds": { "x": 12.0, "y": 8.0, "width": 96.0, "height": 32.0 } }
  ]
}
```

`bounds` is optional per node (logical-pixel `x`, `y`, `width`, `height`) and is
omitted from the output when absent.

## Migration

Version 1 documents have no geometry. `DesignNode::from_json` accepts them and
relabels them as version 2 with every `bounds` absent, so old saved documents
keep loading. Unsupported versions (anything other than 1 or 2) and malformed
documents return `DesignCodecError` rather than being silently coerced.

## Structure rules

The flat node list is preorder. The first item is the only root and must have a null parent. Every later item has a zero-based `parent_index` that points to an earlier item on the active ancestor path; a reference to an earlier node whose subtree has already closed is rejected. This preserves sibling order and lets the codec reject missing, forward, non-preorder, cyclic, or multiple-root structures without recursive JSON traversal. IDs must be non-empty and unique; kinds must be non-empty. Unknown fields are rejected.

The codec preserves the design model's `id`, `kind`, optional `bounds` and parent/child structure. It does not yet persist component properties, layout/style values, assets, bindings, or editor metadata. The schema is still a prototype, not a compatibility promise: the migration above is the only supported upgrade path so far, and a forward/backward compatibility policy is not settled.

Deep-tree encoding and reconstruction are iterative. Tests cover ordered round-trips, v1 migration, bounds round-trips, invalid versions and parent references, duplicate IDs, malformed/unknown fields, and a 12,000-node chain. These tests do not establish durable storage, crash recovery, concurrent edits, or Studio editor behavior.

## Editor geometry operations

The editor model (`rih_studio::Editor`) can edit a node's bounds with full undo/redo:

- `set_bounds(id, Some(bounds))` sets exact geometry; `set_bounds(id, None)` clears it.
- `resize(id, width, height)` keeps the origin; a node without bounds starts as a zero box at the origin.
- `translate(id, dx, dy)` keeps the size.

Bounds are constrained to finite coordinates and a non-negative size; anything else returns `DesignMutationError::InvalidBounds` and records no history. The interactive editor GUI is the `studio_editor` example (`cargo run -p rih --example studio_editor`): a design tree, an artboard with click-to-select and drag-to-move, an inspector with steppers, and keyboard nudges, all over this model.
