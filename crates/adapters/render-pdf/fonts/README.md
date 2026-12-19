# Fonts

`NotoSans-Regular.subset.ttf` and `NotoSans-Bold.subset.ttf` are subsets of Noto Sans, the only
fonts the PDF renderer embeds. Licence: SIL Open Font License 1.1, in `OFL.txt` (copied from the
same release). Noto Sans declares no Reserved Font Name, so the subsets may keep the family
name.

## Source

- Release `NotoSans-v2.015` (2024-11-20) of https://github.com/notofonts/latin-greek-cyrillic
- File: https://github.com/notofonts/latin-greek-cyrillic/releases/download/NotoSans-v2.015/NotoSans-v2.015.zip
  (SHA-256 `0c34df072a3fa7efbb7cbf34950e1f971a4447cffe365d3a359e2d4089b958f5`)
- Inputs from the zip: `NotoSans/unhinted/ttf/NotoSans-Regular.ttf`
  (SHA-256 `f3961a9cde016d41a4879aecda1474d3a36d6bf54fa0e4643de029cc2248b0e8`) and
  `NotoSans/unhinted/ttf/NotoSans-Bold.ttf`
  (SHA-256 `87cb2d84472a7d66da659ee47b6cdb9552326e8c128245231f191b6ac72529d9`), and `OFL.txt`.

## Coverage

Basic Latin, Latin-1 Supplement, Latin Extended-A, and the symbols the app prints: `–` U+2013,
`—` U+2014, `‘ ’ “ ”` U+2018, U+2019, U+201C, U+201D, `•` U+2022, `…` U+2026, `−` U+2212
(`×`, `÷` and `$` are in the ranges above). Anything else is drawn, and extracted, as `?`.

## How they were made

With fonttools 4.61.1 (`pyftsubset`) in a throwaway virtualenv under `target/` (nothing installed
system-wide), from the repository root:

```sh
python3 -m venv target/fontwork/venv
target/fontwork/venv/bin/pip install 'fonttools==4.61.1'
# unzip the release into target/fontwork/x, then for each weight:
for w in Regular Bold; do
  target/fontwork/venv/bin/pyftsubset target/fontwork/x/NotoSans/unhinted/ttf/NotoSans-$w.ttf \
    --unicodes="U+0020-007E,U+00A0-017F,U+2013,U+2014,U+2018,U+2019,U+201C,U+201D,U+2022,U+2026,U+2212" \
    --layout-features='' --no-hinting --name-IDs='0,1,2,3,4,5,6,13,14' --drop-tables+=DSIG \
    --output-file=crates/adapters/render-pdf/fonts/NotoSans-$w.subset.ttf
done
```

The command is reproducible (run twice, same bytes). Results, 340 glyphs each:

| file | bytes | SHA-256 |
|---|---|---|
| `NotoSans-Regular.subset.ttf` | 21,392 | `1fc01c84e08120be6f701dc7324ba19faffd8a41c0b6dfff512a32fc12a79000` |
| `NotoSans-Bold.subset.ttf` | 21,336 | `427de9d2c38f7a49395aa11b5231e04572cecea3bc4f7ce05ec616aac66d38b7` |

No layout features (kerning, ligatures) are kept: the renderer places one glyph per character.
