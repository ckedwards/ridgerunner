# File-type icons

A file's icon in Files, Changes and Waxwing, by its type, drawn in its own colors by
`crates/app/src/file_icon.rs`, which says which names and extensions each one is for.

They're from [Material Icon Theme](https://github.com/material-extensions/vscode-material-icon-theme),
its `icons/` folder at commit `5522c846f8c7db9780bce97e2c7ccafc92f8a559` (after v5.41.0), unchanged,
under the MIT license in `LICENSE-material`: a curated set of about 70 common types, not the theme's
900. A type with none here has Lucide's outline `file.svg` from `../icons/`.

The logos are their owners' trademarks, used only to show a file's type.

To add one, take its SVG from the same folder by the theme's name, add the name to `ICONS` in
`file_icon.rs` and map names or extensions to it there; a test checks that every icon is used and
every one used is here.
