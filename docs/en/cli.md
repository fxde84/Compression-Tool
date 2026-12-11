# Command-line guide

[Deutsch](../cli.md) · **English** · [All English guides](README.md)

`compression-tool` runs the same local processing as the desktop app. The Windows packages contain the desktop app. At build time, the Windows and Linux CI artifacts contain the CLI and MCP binaries. You can also build them with `cargo build --release --locked -p compression-tool -p compression-mcp`. On Windows the binaries end in `.exe`. For audio and video, keep FFmpeg and FFprobe on PATH.

## Convert or optimize an image

```sh
compression-tool capabilities
compression-tool plan "input/Image.png" "output/Image.png" --preset fast > plan.json
compression-tool run --plan plan.json
compression-tool run "input/Logo.png" "output/Logo.webp"
compression-tool run "input/Photo.jpg" "output/Photo.jpg" --preset thorough
compression-tool run "input/Poster.psd" "output/Poster.webp"
```

Image planning checks the source, selected operation, and destination. The source hash is checked again on execution. Inputs and outputs should have different paths for ordinary optimization. Existing output files are preserved. Save plans as UTF-8 without a BOM.

- Lossless PNG optimization uses `fast` by default. Choose `thorough` for a larger search, `adaptive` for content-based trials, or `smallest_pixel_exact` to try an exact palette when appropriate. For required RGBA, use an RGBA preset. Qualifying results preserve decoded pixels, including transparent pixels and the original precision.
- Existing JPEGs can be optimized at the original dimensions without changing the image coefficients. Resizing or lossy re-encoding requires a quality setting. WebP conversion is lossless by default. Use `--webp-lossy 80` to choose lossy compression explicitly.
- Photoshop import reads the stored composite from supported RGB PSD v1 files with 8 bits per channel. A Photoshop document with a missing composite can be saved again with **Maximize PSD and PSB File Compatibility**. Export the composite to WebP.

## Convert audio

```sh
compression-tool audio inspect "Recordings/Intro.wav"
compression-tool audio run "Recordings/Intro.wav" "Archive/Intro.flac"
compression-tool audio plan "Recordings/Intro.wav" "Web/Intro.mp3" --bitrate-kbps 96 > audio-plan.json
compression-tool run --plan audio-plan.json
```

The destination ending selects the codec. `.flac` supports lossless compression for integer PCM, ALAC, and FLAC up to 24 bits. `.wav` writes uncompressed PCM. `.mp3`, `.m4a` (AAC), and `.opus` use a selected bitrate of 64, 96, 128, 192, or 256 kbit/s. The default is 128 kbit/s. MP3 supports mono and stereo and has lower bitrate limits at low sample rates. Opus outputs 48 kHz. Tags, cover art, and chapters are omitted. Reports list the input and measured output sizes.

## Convert OBS recordings

```sh
compression-tool video inspect "Recordings/Stream.mkv"
compression-tool video plan "Recordings/Stream.mkv" "Web/Clip.webm" --audio-stream 2 --max-bytes 25000000 > video-plan.json
compression-tool run --plan video-plan.json
compression-tool video run "Recordings/Stream.mkv" "Web/Clip.mp4" --audio-stream 2
```

The source must be supported H.264 in MP4 or MKV, progressive 8-bit SDR 4:2:0, with even dimensions and a constant frame rate. MP4 outputs H.264 with AAC. WebM outputs VP9 with Opus. `video inspect` lists the absolute stream index for each audio track. Use the chosen AAC track index with `--audio-stream`. A single supported track can be selected automatically and a silent source stays silent. The optional `--max-bytes` caps the complete output. If the limit cannot be met, the report sets `byte_limit_unmet` and includes `smallest_tested_bytes`. Duration, dimensions, and frame rate are preserved.

For a batch, save a job like this as `batch.json`. Paths are relative to the job file.

```json
{
  "output_root": "Web",
  "format": "webm",
  "items": [
    {"source": "Recordings/First.mkv", "audio_stream_index": 2, "max_bytes": 25000000},
    {"source": "Recordings/Second.mp4", "audio_stream_index": 1, "max_bytes": 10000000}
  ]
}
```

```sh
compression-tool video plan --batch batch.json > batch-plan.json
compression-tool run --plan batch-plan.json --progress
```

## Reusable image recipes

Plans list destination paths, sizes, operations, and image hashes. A recipe describes the intended outputs and can be reused with a source folder, a ZIP, or individual files. Each `outputs` entry can define a size, format, codec preset, quality, metadata, subfolder, and optional source conditions.

```sh
compression-tool plan --recipe examples/mehrgroessen.json --input "Images" --output "Delivery" > image-plan.json
compression-tool run --plan image-plan.json --progress > report.json
compression-tool run --recipe examples/mehrgroessen.json --input "Images.zip" --output "Delivery" --progress
compression-tool plan --recipe examples/mehrgroessen.json --file "Photos/Lake.jpg" --file "Studio/Portrait.jpg" --output "Delivery"
```

- Use repeated `--include-source` arguments to select folder-relative files or full ZIP entry names. For separate files, repeat `--file` in the desired order. Folder and ZIP imports preserve relative subfolders unless `preserve_folders` is false.
- Use `name` at recipe or variant level, for example `{name}_{original_width}x{original_height}_{width}x{height}`. The CLI adds the extension. `{index}` identifies the source within the job. `label` names the variant in the editor and report. [Complete naming token table](../cli.md#mehrgrößen-rezepte-für-ordner-und-zip)
- Use `when` on a variant for source format, minimum oriented dimensions, or transparency. Use `copy_original` for a verified, byte-identical copy. `skip_if_larger` skips a larger candidate and can be overridden per variant. `use_input_folder` supplies a default destination. An explicit `--output` takes precedence.
- Size-limited JPEG or WebP variants accept `max_bytes` with an optional `min_quality` and maximum `quality`. The search uses the requested output dimensions. When all candidates exceed the cap, the report records the smallest candidate and skips the variant.
- Source originals are kept by default. Replacement requires one variant planned at the original path and all associated outputs to pass verification. Moving originals to the Recycle Bin or deleting them also requires verified outputs. ZIP inputs keep their originals.
- Scaling supports width, height, percentage, short edge, long edge, and a box with a fit mode. The shared-crop feature applies one visible-content rectangle before generating all sizes. Metadata policies and format-specific restrictions are documented per output. [Format and metadata reference](../cli.md#formate-bei-größenänderungen)

Each output can specify `resize.photo_edit` with a clockwise `rotation` of 0, 90, 180, or 270 degrees and an optional `crop` object containing `x`, `y`, `width`, and `height` in pixels. The default `order` is `rotate_then_crop`. Use `crop_then_rotate` for coordinates before rotation. Both operate after display orientation and any shared series crop and before resizing. Use `"size":{"mode":"original"}` to keep the edited dimensions. [JSON example](../cli.md#drehen-und-zuschneiden-pro-ausgabe)

## Reports, progress, and resources

Commands return JSON on stdout. `--help` prints command help. Exit code `0` indicates a valid query, plan, or successful run. `1` indicates a failure, including an unmet video limit. `130` indicates cancellation. `--progress` writes JSON lines to stderr and keeps the final report on stdout. When you resume a saved plan, sources are verified and occupied destinations are skipped.

For image batches, the report lists outputs in job order. `size_change` reports the signed byte and percent difference for a written file. `size_totals` counts each source with a successful output once. `performance` records available resources and peak reservations. Set limits per job with `--threads` and `--ram-mib`. `BILDKERN_THREADS` and `BILDKERN_RAM_MIB` can set process-level limits.

Keep the delivery manifest to check an export later, identify missing or changed results, and repair only the affected files. [Delivery verification](delivery.md)
