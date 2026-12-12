# Windows handbook

**English** · [Deutsch](../handbuch.md) · [All English guides](README.md)

This handbook follows the development version. For guides for your installed version, see the [release notes](https://github.com/fxde84/FX-Compress-and-Convert/releases). [Windows screenshots](../screenshots/README.md)

## Install or run portable

Choose the x64 installer or portable ZIP on the [release page](https://github.com/fxde84/FX-Compress-and-Convert/releases/latest). Open the installer, choose English or German, and follow the wizard to add the app to the Start menu for your Windows account. For portable use, extract the entire ZIP into a writable folder and open `compression-desktop.exe`. Close it before moving the folder. The portable folder contains its own `Daten/WebView2` profile and `Daten/Logs`.

Both downloads include FFmpeg and FFprobe and use the Microsoft Edge WebView2 Runtime. If the runtime is missing, the startup message offers Microsoft's download page. To verify either download, run `Get-FileHash -Algorithm SHA256 <download-file>` in PowerShell and compare the hash with the matching `.sha256` file.

## Use the main window

Choose **Images**, **Video**, or **Audio** to prepare an export. Use **Metadata** for tags on loaded files. Add sources on the left, choose settings and a destination in the middle, and preview or export on the right. Switching tabs preserves their selections and settings. **New job** clears the current tab. Drag files into the window or paste files copied in Explorer with **Ctrl+V** to open the matching tab. Focus an **i** button with Tab, open it with Enter, and close it with Esc.

**Language** offers **System**, **Deutsch**, and **English**. German variants of the Windows display language select German. Other Windows display languages select English. The app applies the language immediately and remembers your selection. **Appearance** offers **System**, **Light**, and **Dark**. System follows the Windows theme while the app runs.

At launch, the app checks GitHub for a newer stable release. **Open download** opens the official release page. **Later** dismisses the notice for that session. Exports run locally and work offline.

## Edit metadata

[Metadata screenshot](../screenshots/development/metadata-en.png)

Choose **Metadata** to see files already loaded in **Images**, **Video**, and **Audio**. **Edit metadata** in the middle column of a media tab opens the same view filtered to that tab. Choose **All** to see every source, including files excluded from a recipe. Paths and ZIP member names distinguish files with identical names.

1. Select one file on the left. Search fields and values in the middle. Technical details appear under **Read only**.
2. Edit a value or clear it to remove it. Image copyright can only be replaced. Review changes on the right. Drafts are separate for each file and stay available during the session.
3. Choose **Export copy** to write just that file in its original format. The default name adds `-meta` beside the source or ZIP. Existing files are never overwritten. The app reads back edited fields and reports values the format could not retain.
4. **Discard changes** affects the selected file. **New job** in **Metadata** clears metadata drafts. Source lists, recipes and reviewed plans in the other tabs remain intact. To convert a file with the new tags, use the exported copy as the source.

JPEG, static PNG and static WebP support selected EXIF text, existing descriptive XMP properties, image copyright and, for PNG, unambiguous text fields. Use XP fields for Unicode. Other image types may be listed without editable fields. WAV, FLAC, MP3, M4A, Ogg, Opus, MP4 and MKV support format-specific tags such as title and artist. The app copies media without re-encoding. Clearing fields does not sanitize a file. Old values can remain in unused EXIF data.

## Images

1. Open individual images, select a folder, or open a ZIP. A folder or ZIP replaces the previous selection. Tick the files you want and use **Format** to narrow the list. **All formats** restores the full list and its existing checkmarks. Click a column heading to sort it.
2. Select a recipe. **Optimize file size · Keep dimensions** starts with **Same as source** and **Original dimensions**. **Convert to WebP · Keep dimensions** produces lossless WebP. **Optimize PNG size losslessly** tries pixel-identical PNG encodings. **Export each image as two PNGs** caps the short edge of one output and the long edge of the other at 1200 px, without upscaling.
3. Choose a destination or leave it blank for the default **Export** subfolder in the source folder or alongside a ZIP or the first selected file. A recipe can use the source folder directly instead.
4. Choose **Create preview** to check output names, paths, dimensions, and conflicts. The preview also lists variants omitted by source conditions.
5. Choose **Start export** to write the files. In a compact window, expand **Job size comparison** to see the totals. The comparison counts each source with a saved variant once and sums all saved outputs. It shows the resulting savings or increase.

### Photoshop PSD to WebP

Add a supported RGB PSD v1 with 8 bits per channel and a usable stored composite. **Same as source** exports that composite as WebP. The WebP recipe also works here and retains the image dimensions. Photoshop's **Maximize PSD and PSB File Compatibility** can write the composite when saving. The app uses that flattened image, including supported transparency and the embedded color profile.

### Preview, compare, and inspect batches

Click **Image preview** on a planned variant to generate a temporary candidate in memory. The dialog shows the source, candidate, measured file sizes, and any result from a quality search. **Estimate file size** measures up to three sources. It can project the result for comparable batches or display the measured sample. A large preview may show the original first while the output is generated.

After export, **Compare images** opens the saved variant alongside the original. Use **1:1** to inspect pixels and switch backgrounds to check transparent edges. The visual comparison supports static PNG, JPEG, and WebP, plus PSD composite to WebP.

**Open proof sheet** shows twelve outputs per page at actual pixel size. Filters apply to all pages. Use them to view a specific recipe variant or find missing or omitted files. **Recheck files** refreshes their status. Select an output for an individual view or an original comparison. [Proof sheet screenshot](../screenshots/development/proof-sheet-en.png)

### Edit recipes

Choose **New** to start a draft, **Open…** to edit a JSON recipe, or **Save as…** to save it. A linked JSON file is reread for each preview. The [examples](../../examples/) work with the desktop app and CLI.

- Each output variant has its own output format, dimensions, name, and subfolder. Expand or collapse it from its heading. A custom variant name identifies it in the UI and reports.
- Scale by width, height, percentage, short edge, long edge, or **Bounding box**. Proportional fitting can produce a smaller result than the box. Padding fills the empty space, cropping trims the excess, and stretching sets both dimensions independently. Enable upscaling when the image needs to grow.
- Under **More variant options**, customize filename tokens, encoding, and the per-variant size rule. `{name}_{width}` produces `logo_64.png` for a 64-pixel-wide export of `logo.png`. A blank variant pattern uses the recipe pattern.
- Under **Source image conditions**, set accepted formats, transparency, or minimum oriented dimensions. Leave all conditions empty to process every selected source.
- **Include a byte-identical copy of the original** adds the original, including metadata, to the delivery. It can have its own filename and subfolder. The app verifies the copy by SHA-256.
- **Shared crop** finds one bounding rectangle around visible pixels in aligned, equally sized PNG masters. It includes faint shadows. Padding is measured in source pixels before scaling.
- **Use the source folder as the default destination** saves directly in that folder, next to the ZIP, or next to the first selected file. An explicit destination takes priority. **Skip outputs larger than the source** compares file sizes after encoding, with an override per variant.
- **Keep** preserves originals. Replacement needs exactly one output at the original file path. Replacement, moving to the Recycle Bin, and permanent deletion require verified outputs for that source. ZIP sources use **Keep**.

### Rotate and crop photos

[Recipe editor screenshot](../screenshots/development/rotate-and-crop-en.png)

Under **More variant options → Rotate and crop**, choose a clockwise quarter turn or enable **Set crop rectangle**. Enter the left and top offsets and the width and height in pixels. The top-left pixel is (0, 0). **Rotate, then crop** uses coordinates in the rotated photo. **Crop, then rotate** uses the upright original, including camera orientation. The variant size applies afterwards. Create two variants to use different crops for a shop image and a banner. Preview the plan to see the order and dimensions, then open the image comparison for supported formats.

### Size limits and PNG optimization

For JPEG or WebP, set **File size limit (bytes)** to a value such as `500000` for 500 kB. The app tries lossy quality levels at the selected dimensions. It saves the highest tested quality that fits. **Minimum quality** limits how far it can reduce quality. If all trials exceed the limit, the output is skipped and the smallest tested size is shown.

For a static PNG, **Adaptive · Lossless PNG** starts with a quick encoder and tests candidates suited to the image. **Smallest file size · Pixel-exact** compares lossless encodings and can choose an exact palette. RGBA-specific presets retain the required color type. Optimization at original size preserves decoded pixels, including alpha and colors under fully transparent pixels. With resizing, verification compares the encoded output with the already resized pixels.

### Copyright and delivery verification

Under **More recipe options**, enable **Edit copyright notice** for supported JPEG, static PNG, and static WebP outputs. Fill empty notices or replace existing ones. To edit only the notice, use **Same as source** and **Original dimensions** and leave quality blank. The preview lists the proposed change for each photo.

Enable **Save a verification manifest during export** before an export that keeps the originals. The file `bildlieferung.json` records verified outputs. Later, choose the same sources and destination and select **Check delivery**. The app identifies missing, changed, and outdated outputs. Review the repair plan before choosing **Regenerate files**. Valid outputs are preserved. [Delivery check screenshot](../screenshots/development/delivery-check-en.png)

### Completion actions and logs

Choose completion actions for a successful image export. The app can play a sound, open the destination, clear the source list, exit, or request Windows shutdown. The selection applies once. An incomplete export leaves the window and selection available. The app saves the completion report before exiting or requesting shutdown.

Expand **Log** to see the version number and the current local JSONL log and open its folder. On the command line, run `compression-tool --version`. A suffix such as `-dev.2` marks a development build. `-rc.1` marks a release candidate. Installed and development builds use the app profile under `%LOCALAPPDATA%`. The portable app writes to `Daten/Logs`. Logs can contain file paths and technical errors. Check the contents before sharing a log.

## OBS video

Open compatible H.264 recordings in MP4 or MKV format. Supported sources are progressive 8-bit SDR, 4:2:0, with even dimensions and a constant frame rate.

1. Choose **MP4** for H.264 and AAC, or **WebM** for VP9 and Opus. Both encode lossily at the original dimensions.
2. Choose one supported AAC source track by its name or number. A video with no audio can produce a silent export.
3. Set a destination and optionally enter **Upload limit in MB**. One MB equals 1,000,000 bytes. The cap applies to the complete file. If it cannot be met, the app reports the smallest tested size and leaves the target unwritten.
4. Click **Check export** and then **Export MP4** or **Export WebM**. The result shows original size, output size, and the difference.

For multiple recordings, assign a common output format and destination folder. **Apply to all** copies the common upload limit to individual recordings. **Per recording** lets you change a track or limit for one file. Check the batch before exporting. A failed or skipped item does not overwrite an existing destination.

## Audio

Open WAV, FLAC, MP3, M4A, Opus, or Ogg audio files. Choose lossless **FLAC** for supported integer PCM, ALAC, or FLAC up to 24 bits. Pick **MP3**, **M4A (AAC)**, or **Opus** for a lossy export and select a bitrate. **WAV (PCM)** writes uncompressed audio for editing. Tags, cover art, and chapters are omitted.

Choose a file for a single source or a folder for a batch. **Check export** checks the source, format, and destination. **Start export** converts files and shows their sizes and any skipped or failed entries. Existing destinations are preserved.

## Build and test

Build the Windows interface with [Node.js 24 and the Rust and codec tools](../handbuch.md#cli-bauen-und-verwenden). Builds also require Python 3.11 or later to calculate the version. Set `FX_PYTHON` to select a specific interpreter. Numbered builds require a full Git history. Builds from source archives or shallow clones carry the `-dev.0+local` suffix. Run from the repository root.

```powershell
npm.cmd ci --prefix apps/desktop
npm.cmd run build --prefix apps/desktop
cargo build --release --locked -p compression-desktop --features desktop
.\target\release\compression-desktop.exe
```

Development builds and the CLI need FFmpeg and FFprobe on PATH for audio and video. Build the CLI with `cargo build --release --locked -p compression-tool`. The [command-line guide](cli.md) covers reusable plans and recipes.

```powershell
python -m pip install Pillow==13.0.0 playwright==1.58.0
cargo fmt --all -- --check
cargo test --release --locked -p compression-desktop --features desktop
python tests/integration/desktop_windows.py target/release/compression-desktop.exe target/release/compression-tool.exe --language-only
python tests/integration/desktop_windows.py target/release/compression-desktop.exe target/release/compression-tool.exe --updates-only
```

Package with the pinned [BtbN FFmpeg archive](https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-09-30-13-08/ffmpeg-n9.0.2-17-g2a571b6068-win64-lgpl-shared-9.0.zip). The packagers check its SHA-256 digest. The installer uses Inno Setup 6. The supplied tests verify the portable data folder, bundled tools, installation and Start menu launch, and uninstallation. Use a test account without a registered installation for the setup integration test. [Packaging commands and further test options](../handbuch.md#windows-app-bauen-und-prüfen)

Start the full Windows and Linux workflow manually from **Actions → Build und Abnahme → Run workflow** and select the intended branch. [GitHub Actions](https://github.com/fxde84/FX-Compress-and-Convert/actions/workflows/build-manuell.yml)
