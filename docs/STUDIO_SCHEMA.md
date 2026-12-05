# Studio design-tree JSON (prototype)

`rih-studio` can encode and decode its current `DesignNode` tree as compact or pretty-printed JSON:

```rust
let json = root.to_json_pretty()?;
let restored = DesignNode::from_json(&json)?;
```

This is a serialization primitive, not file I/O. Applications choose where and how to store the returned string.

## Version 1 shape

```json
{
  "schema_version": 1,
  "nodes": [
    { "id": "root", "kind": "Column", "parent_index": null },
    { "id": "toolbar", "kind": "Container", "parent_index": 0 },
    { "id": "save", "kind": "Button", "parent_index": 1 },
    { "id": "content", "kind": "Container", "parent_index": 0 }
  ]
}
```

The flat node list is preorder. The first item is the only root and must have a null parent. Every later item has a zero-based `parent_index` that points to an earlier item on the active ancestor path; a reference to an earlier node whose subtree has already closed is rejected. This preserves sibling order and lets the codec reject missing, forward, non-preorder, cyclic, or multiple-root structures without recursive JSON traversal. IDs must be non-empty and unique; kinds must be non-empty. Unknown fields are rejected for this version.

The codec preserves only the current design model's `id`, `kind`, and parent/child structure. It does not yet persist component properties, layout/style values, assets, bindings, or editor metadata. Version `1` is an initial prototype, not a compatibility promise: migrations, forward/backward compatibility policy, and persisted property schemas are not implemented. Unsupported versions and malformed documents return `DesignCodecError` rather than being silently coerced.

Deep-tree encoding and reconstruction are iterative. Tests cover ordered round-trips, invalid versions and parent references, duplicate IDs, malformed/unknown fields, and a 12,000-node chain. These tests do not establish durable storage, crash recovery, concurrent edits, or Studio editor behavior.
