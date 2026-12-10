# Reference names for saved recipes

[Deutsch](README.md) · **English**

`referenz.json` records the output paths that earlier Windows builds displayed and wrote for each fixture. The compatibility test compares against these saved results offline.

| Recipe | Provenance and checks |
| --- | --- |
| `mehrgroessen.json` | Original example recipe. Four sizes preserve source names and subfolders. [Build 298f142](https://github.com/fxde84/FX-Compress-and-Convert/actions/runs/46182619915) |
| `masse-uhr.json` | Naming from the original regression test. Two variants combine oriented source dimensions, output dimensions, extension, and export time. A third has literal braces around tokens added later. [Build 298f142](https://github.com/fxde84/FX-Compress-and-Convert/actions/runs/46182619915) |
| `fotonamen.json` | Original photo recipe using batch title, capture date, and image title. The second photo falls back to sequential number `002`. [Build fe462ef](https://github.com/fxde84/FX-Compress-and-Convert/actions/runs/46190228083) |
| `dateiangaben.json` | Outputs go to `Original` and `Web` without the source folder hierarchy. Names exercise the sequential index, file date, and file size. [Build 363ccf6](https://github.com/fxde84/FX-Compress-and-Convert/actions/runs/46192602671) |

`foto-mit-groesse` loads `fotonamen.json` and saves a copy that adds `{size_bytes}` ahead of the capture date. Build `363ccf6` supplies its recorded output names too.

## Reference photos

`Sommerreise.zip` contains two different crops from the bundled NASA photo. Both files are called `DSC_4822.jpg` and have different subfolders, orientations, and capture dates. The test sorts by path, so the first entry stored in the ZIP runs second. It has no title. The ZIP entries have fixed creation and access times, and the archive keeps JPEG byte counts consistent across platforms. [Photo provenance](../README.en.md#avif-and-heic-photo-references)

Regenerate the archive using Pillow 13.0.0. The expected digest is in `referenz.json`.

```sh
python tests/fixtures/recipe-compat/make_album.py Sommerreise.zip
```

## Run the comparison

`cargo test --release --locked --workspace` checks the time-based recipe at the exact UTC second of the original export. The CLI test loads all recipes and compares planned, reported, and written paths for each photo. Outputs using export time must share a timestamp between the start and end of planning.

```sh
python tests/integration/recipe_compat_cli.py target/release/compression-tool.exe
```

To compare directly with the earlier builds, put each binary in `DIRECTORY/<seven-character commit ID>/` and add `--history-dir DIRECTORY`. On Linux, use the filename `compression-tool`.
