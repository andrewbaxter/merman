# merman-tool

Structural reading and editing of merman syntax tree files (e.g. alligatorus `.atz`, zstd-compressed JSON). The
syntax of a file comes from the merman config near it (`merman.json`, or `$MERMAN_CONFIG`). Every command prints
JSON. Flags may come before, between or after the positional arguments (a list of files ends at the first flag, so
the files of a list are given together); an argument starting with `--` is never taken as a file, reference or JSON
value, so an unknown flag is an error.

## References

`FILE#REF` names a place in a file; commands take `FILE` and `REF` separately. `REF` is an element id (the JSON
object whose `id` it is) followed by an optional jq path below it, e.g. `16.variant.bind.value`; without an id the
path starts at the file's root (`.v1[0]`). A leading `#` is accepted. A trailing slice selects a range:
`12.variant.seq[1:3]` (array elements 1 and 2), `17.variant.literal.str[0:3]` (the first three characters).

## Patterns

`find`, `replace` and `delete-matching` take a JSON pattern; `replace` also takes a template. An object matches
objects having at least its keys, an array matches arrays of the same length elementwise, a scalar matches an equal
scalar (with `find --regex`, a string matches the strings its regular expression matches). An object whose only key
is one of these operators is not structural:

- `{"$hole":"name"}` matches anything and binds it to `name` (a second use of the name must match an equal value,
  ids aside); in a template it is replaced by the bound value.
- `{"$literal":V}` matches (in a template: produces) `V` itself, uninterpreted, so `V` may contain `$` keys.

Any other `$` key, or an operator object with more than one key, is an error.

## Commands

Reading:

- `get FILE REF [--up N] [--depth N]`: the canonical reference, the id and the JSON at `REF`. `--up` goes `N` jq
  levels up, `--depth` elides deeper nesting.
- `context FILE REF`: the enclosing elements from the root down (reference, syntax type, field, names).
- `defs FILE`: the top-level expressions.
- `names FILE REF`: the strings under `REF` with counts.
- `imports FILE|DIR...`: one line per entry of each import. A directory contributes its module files (those whose
  syntax declares an import type); a named file whose syntax has none is an error.
- `find FILE PATTERN [--within REF] [--regex] [--depth N]`: every value matching the pattern (syntactic).
- `check FILE|DIR...`: every element matches a type of the syntax, ids are unique and assigned.
- `dups FILE|DIR... [--min N] [--top N] [--budget]`: repeated subtrees. An import (a syntax type with an `import`
  field) is a reference to another module, not code: it counts as one node, equal to imports of the same target.
- `diff A B [--expect-same]`: an id-insensitive structural diff.
- `show FILE`: the decoded JSON.

Editing (each checks the result against the syntax before writing, writes atomically, and `--out COPY` writes a
copy instead of replacing `FILE`):

- `set FILE REF`: replaces the JSON at `REF` with the JSON on stdin (a slice takes an array or string to splice in).
- `delete FILE REF`
- `insert FILE REF before|after|into [--index N]`: inserts the JSON on stdin; `into` takes an array reference.
- `replace FILE PATTERN TEMPLATE [--within REF] [--all]`
- `delete-matching FILE PATTERN [--within REF] [--all]`
- `copy FILE FROM REF before|after|into [--from-file F] [--index N]`
- `move FILE FROM REF before|after|into [--index N]`
- `extract FILE REF NAME [--all]`: binds the expression at `REF` to `NAME` before its statement and uses the name
  there (with `--all` also at its equal copies later in that statement list).
- `batch FILE`: applies a JSON array of edit operations (below) from stdin.

An edit whose pattern matches more than once fails unless `all`. New elements given an id of `-1` get an id
assigned; ids copied from elsewhere in the file are reassigned.

Other: `compile`, `errors` (reads `at build` output on stdin), `merge BASE OURS THEIRS PATH` (git merge driver).

## Batch operations

`batch FILE [--out COPY]` reads a JSON array of operation objects from stdin. The operations apply in order, in
memory, each to the result of the ones before it (references are resolved against that result); the file is
checked and written once at the end. If any operation fails nothing is written and the error names the failing
operation's index. The output is one report object per operation.

Each operation is an object with an `"op"` key naming it; the other keys are its fields. Unknown keys are errors.
Fields marked optional may be left out. `REF` fields are references as above (without the file); `PLACE` is one of
`"before"`, `"after"`, `"into"`.

| `op` | Fields |
| --- | --- |
| `"set"` | `reference`: REF, `value`: JSON |
| `"delete"` | `reference`: REF |
| `"insert"` | `reference`: REF, `place`: PLACE, `index`: integer (optional), `value`: JSON |
| `"replace"` | `pattern`: JSON pattern, `template`: JSON template, `within`: REF (optional), `all`: boolean (optional, default `false`) |
| `"delete_matching"` | `pattern`: JSON pattern, `within`: REF (optional), `all`: boolean (optional, default `false`) |
| `"copy"` | `from`: REF, `reference`: REF, `place`: PLACE, `from_file`: path (optional; `from` is then in that file), `index`: integer (optional) |
| `"move"` | `from`: REF, `reference`: REF, `place`: PLACE, `index`: integer (optional) |
| `"extract"` | `reference`: REF, `name`: string, `all`: boolean (optional, default `false`) |

`place` `"before"`/`"after"` take a reference to an array element; `"into"` takes a reference to an array and
inserts at `index` (default: the end). `index` is only used by `"into"`. A slice `reference` in `set` replaces the
slice (an array into an array, a string into a string) and in `delete` removes it; `insert`, `copy` and `move`
references can't have a slice.

Reports: `delete` gives `deleted` (the reference), `delete_matching` gives `deleted` (the references), `extract`
gives `replaced` (how many uses were replaced); every operation that wrote elements also gives `references`, the
references of the written elements after the edit.

Example:

```json
[
  {"op": "set", "reference": "16.variant.bind.value", "value": {"id": -1, "variant": {"literal": {"int": "1"}}}},
  {"op": "replace", "pattern": {"id": {"$hole": "i"}, "variant": {"literal": {"str": "a"}}},
    "template": {"id": {"$hole": "i"}, "variant": {"literal": {"str": "b"}}}, "all": true},
  {"op": "move", "from": "12.variant.seq[3]", "reference": "12.variant.seq", "place": "into", "index": 0}
]
```
