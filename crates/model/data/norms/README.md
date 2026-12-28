# Norm packs

Schema: `pack.schema.json`; checker: `crates/model/src/checks/norm_pack.rs`.

## Texts
Rule `text` (and dim `text`) holds English only. Translations live in the UI locale bundles
`crates/ui/data/i18n/<locale>/norm_rules.json` under `norm_rule.<rule id>` and
`norm_dim.<pack>.<dim key>`; a missing one falls back to English. Inline `<locale>` entries
in a user pack still load and win over the bundle.

## Row status
Every row says where its number comes from: `read` (in the source named), `own` (our choice, not a
norm value), `unconfirmed` (free official text not read yet), `paid` (attributed to a paid source),
`none` (no number). `unconfirmed` and `paid` rows are shown with a "please check" mark, never give
a hard finding and are listed apart from the rules that passed.

## Reference key set
The `de` pack is the reference: every key and rule it owns must appear in a full pack
(`FULL_PACKS` in `norm_pack_tests.rs`) as a number, as `"unlimited": true` (the source sets no
limit) or as `"na": true` with the reason in `note` (the country has no such key).

## Type library (`types.json`)
Typical wall, slab and roof build-ups, door and window sizes, stair norms, pipe and duct sizes of
a country; `norm_types.rs` checks it (units, ranges, source, confidence). Lengths are metres,
`orig` keeps the national unit (mm, in). `verified: false` entries carry `confidence` low or
medium and a `note` saying what is unchecked. A project in the country offers these types first
(`Model::country_types`); a country without a file offers nothing yet.
