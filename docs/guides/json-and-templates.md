---
title: JSON and templates
description: The versioned JSON document format, data-driven templates with placeholders, $each and $if, and the JSON Schema they are validated against.
order: 3
---

Both need the `serde` feature on the `lightweight-pdf` crate. The [CLI](../cli/) and the
[JavaScript package](../wasm/) have it built in.

## JSON documents

`Document::from_json(&str)` and `.to_json()` (de)serialise the whole document tree. The root is
versioned:

```json
{
  "schema_version": 1,
  "document": {
    "page_format": "A4",
    "margin": { "top": 40.0, "right": 40.0, "bottom": 40.0, "left": 40.0 },
    "metadata": { "title": "Rechnung RE-2026-0100" },
    "children": [
      { "type": "text", "content": "Rechnung RE-2026-0100", "style": { "size": 24.0, "font": "sans-bold" }, "outline_level": 1 },
      { "type": "table_of_contents" },
      { "type": "list", "items": [{ "marker": "bullet", "content": { "type": "text", "content": "Zahlbar innerhalb 14 Tagen" } }] }
    ]
  }
}
```

(Shortened from `examples/document.json`.)

- Every element is tagged by a `"type"` field (`"text"`, `"table"`, `"list"`, …).
- Unknown fields anywhere in the tree are a parse error, never silently dropped.
- Images embed as base64: `{"bytes_base64": "...", "common": {...}}`.
- `header` and `footer` are optional, each `{ "height": <pt>, "content": <element>, "visible_from": <page> }`
  (`visible_from` defaults to 1). In the texts of `content`, `{page}` and `{total_pages}` are replaced
  on every page, in text, spans, table cells, list items and the children of rows and columns; any other
  `{...}` stays as written. Example, a footer from page 2 on:
  `"footer": { "height": 20.0, "visible_from": 2, "content": { "type": "text", "content": "Page {page} of {total_pages}" } }`.
  In a template, write the placeholders with single braces: `{{...}}` is the template syntax.
- `theme` applies to the texts in `children` that name a role, for example
  `{ "type": "text", "content": "…", "role": "heading1" }`; the role's style then replaces the text's
  own `style`, except for `align`. Texts without a `role`, headers and footers keep their own style.
- A header or footer written in Rust as a closure (`Header::new`, `Footer::new`) cannot be represented;
  `to_json()` refuses it rather than dropping it. Build it with `Header::from_element` or
  `Footer::from_element` to keep it writable to JSON.
- The same `Deserialize` implementation works with other formats (YAML, TOML) through
  `serde_json::from_str::<DocumentSchema>` and friends – bring your own crate.

It is a serialisation format, not a template language: no scripting or expressions.

## Templates

`Document::from_template(template_json, data_json, MissingPlaceholder)` resolves placeholders in a
template document against a separate data document – no Rust code needed for the content:

```json
{
  "type": "table",
  "rows": [
    {
      "$each": "invoice.items",
      "template": [
        { "element": { "type": "text", "content": "{{description}}" } },
        { "element": { "type": "text", "content": "{{amount}}" } }
      ]
    }
  ]
}
```

- `"{{path.to.value}}"` as the entire string value resolves to the data's own JSON type – a number
  stays a number. Text fields such as `content` print a number or boolean as text. Embedded in more
  text, it is always a string.
- A missing path is an error by default; `MissingPlaceholder::Empty` resolves it to an empty text
  instead.
- `{"$each": "items", "template": <value>}` as an array element expands to one copy of `template`
  per element of `items`. Inside, the element's own fields resolve first, then the outer data.
- `{"$if": "path", "then": <value>, "else": <value>}` as an array element is replaced by `then` when
  the value at `path` is truthy, otherwise by `else`, or by nothing if `else` is omitted. Truthy
  means present and not `false`, `null`, `0`, `""` or `[]`. A missing path is falsy, never an
  error, and only the taken branch is resolved. Like `$each`, it only works as an array element
  (document `children`, table `rows`, ...), and the condition is one path: no comparisons,
  negation or expressions – swap `then` and `else` to negate.
- Deliberately no expressions or filters.

```json
{
  "children": [
    { "type": "text", "content": "Invoice {{invoice.number}}" },
    {
      "$if": "invoice.reverse_charge",
      "then": { "type": "text", "content": "Reverse charge: VAT is owed by the recipient." },
      "else": { "type": "text", "content": "VAT {{invoice.vat_rate}} included." }
    },
    { "$if": "invoice.note", "then": { "type": "text", "content": "{{invoice.note}}" } }
  ]
}
```

- `render_template()` resolves a template without building a `Document`, for other consumers of
  the same JSON.

`examples/invoice-template.json` and `examples/invoice-data.json` are a complete pair; the
[showcase](../../../showcase/cli-template/) renders them with the CLI on every site build.

## JSON Schema

The `schemars` feature generates a JSON Schema for the document and template format from the Rust
types. `lwpdf schema` prints it, and the JavaScript package's TypeScript types are generated from
it – nothing is maintained by hand.
