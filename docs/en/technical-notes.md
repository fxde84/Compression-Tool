# Feature and technical notes

[All English guides](README.md) · [Deutsch](../funktionskatalog.md)

## Feature catalog

- **Images**. Supported inputs include PNG, JPEG, WebP, TIFF, HEIC/HEIF, JPEG XL, GIF, and supported Photoshop PSD composites. Outputs include PNG, JPEG, WebP, TIFF, AVIF, HEIC, JPEG XL, and GIF. Each format has its own precision, profile, transparency, animation, and metadata rules. [Input and output matrix](../cli.md#formate-bei-größenänderungen)
- **Image batches**. Choose files, folders, or ZIP sources. Recipes specify multiple independently named outputs, dimensions, metadata, optional byte limits, and conditions for source format, minimum size, and transparency. The app supports shared cropping, exact master copies, a visual comparison, proof sheets, size totals, and delivery repair. [Windows handbook](handbook.md#images)
- **Audio**. Convert to lossless FLAC, uncompressed WAV, MP3, AAC in M4A, or Opus. The exporter reports actual sizes and preserves occupied destinations. [Audio guide](handbook.md#audio)
- **Video**. Convert supported H.264 OBS MP4 and MKV recordings to MP4 or WebM, with per-file track choice and byte limit. Batch reports identify successful, occupied, failed, and canceled outputs. [Video guide](handbook.md#obs-video)
- **Quality checks**. Reference outputs check decoded pixels and alpha, JPEG coefficients where applicable, profiles, oriented dimensions, source fingerprints, and size totals. The image engine estimates memory per source and limits concurrent processing. [Feature catalog and regression coverage](../funktionskatalog.md)

## Adaptive PNG optimization

The `adaptive` preset starts from the fast lossless result. For appropriate images up to 4,194,304 pixels it can try an exact palette of at most 256 entries, including distinct colors under zero alpha. When useful, it also tries another PNG filter. Larger images use the fast result. Use `fast_rgba` or `smallest_pixel_exact_rgba` when RGBA is required.

The December 7 benchmark measured six runs per group after warmup, with one Windows processing thread and 1,024 MiB. The table gives total output bytes and median elapsed time.

| Sources | Fast | Adaptive | Thorough |
| --- | ---: | ---: | ---: |
| 7 icons | 215,158 B / 0.502 s | 206,564 B / 1.445 s | 205,237 B / 1.933 s |
| 3 screenshots | 211,350 B / 0.236 s | 209,558 B / 0.443 s | 199,589 B / 1.081 s |
| 3 photos | 1,079,778 B / 0.477 s | 1,078,989 B / 0.543 s | 1,070,672 B / 1.898 s |

Independent PyPNG decoding verified identical full-precision RGBA values for all three presets, including partially transparent pixels and nonzero RGB under zero alpha. Relevant PNG metadata also matched. [Benchmark method and reproduction](../adaptive-png.md)

## Batch performance and memory

On December 2, a Ryzen 7 7800X3D under Windows 11 processed 1,000 icons into 3,000 PNGs in 109.57, 38.48, and 30.72 seconds with 1, 8, and 16 threads respectively. The 1,000-photo JPEG workload took 633.50, 254.77, and 224.65 seconds. All 12,000 resulting files matched the corresponding serial reference by bytes.

A 768 MiB budget ran one photo at a time even with 16 threads allowed. The engine's reservations describe estimated image buffers. The process working set includes libraries and program state. Use `--threads` and `--ram-mib` to specify limits. [Test data and reproduction commands](../leistung-stapel.md) · [CLI limits](cli.md#reports-progress-and-resources)

## RGBA batches and resizing to 64 pixels

A Windows test with 72 RGBA masters and 216 outputs found identical output bytes for `fast` and `fast_rgba`. On a smaller comparison set of 18 files, `smallest_pixel_exact_rgba` saved 2.13% at 49.48 seconds compared with 0.56 seconds for `fast`. The decoded RGBA values still matched.

Choose `fast_rgba` when the receiving workflow requires four PNG channels. Resize each target directly from the master. Lanczos 3, smooth, and nearest-neighbor produce different detail and edge behavior. Inspect at actual size, especially for fine features and transparency. [RGBA benchmark and filter comparisons](../rgba-stapel.md) · [Filter-comparison recipe](../../examples/icon-filtervergleich-64.json)

## PNG comparison with other tools

A December 4 comparison re-encoded eight PNG samples at original dimensions using the project CLI, Caesium 2.8.5's library, and the tools installed with PNGGauntlet. The project produced 186,315 bytes with `smallest_pixel_exact`, compared with 186,667 bytes for the smallest complete Caesium run. For seven samples processed by both the project and PNGGauntlet, the totals were 182,019 and 185,142 bytes. Independent decoding confirmed exact RGBA values for every successful output, including the 16-bit example where a tool in the PNGGauntlet chain rejected the file.

These measurements cover small test images and specific codec settings. [Full study and comparison method](../marktvergleich.md) · [Raw JSON data](../messdaten/png-marktvergleich-2026-12-04.json)

## Example recipes

Open a recipe in the Windows recipe editor, choose source files or a ZIP, and create a preview. The examples below keep the originals and write into a destination you select.

| Recipe | Output |
| --- | --- |
| [Twitch badges](../../examples/twitch-abzeichen.json) | Square RGBA PNGs at 18, 36, and 72 px, with transparent padding for rectangular images |
| [Compare three filters at 64 px](../../examples/icon-filtervergleich-64.json) | Three versions at up to 64 px on the long edge to compare smooth scaling, Lanczos, and nearest neighbor |
| [JPEG and WebP web photos](../../examples/webfotos-jpeg-webp.json) | Both formats at up to 480 and 960 px width, with dimensions in filenames and no upscaling |

Folder and ZIP runs produced fourteen pairs with identical paths and SHA-256 digests in the regression check. Example quality values are starting points. Use a minimum source width to omit redundant larger variants for small images. [Recipe notes and further development ideas](../rezeptideen.md)

## Large MCP report measurement

A reproducible Windows STDIO test used 1,352 sources and 5,408 outputs. With the revised report flow, the native report was written as a 5,450,318-byte file under the output grant. A SHA-256 check and the 55 returned pages confirmed the same records in the same order. The server remained available for status calls. A separate ZIP regression checked existing targets, invalid page requests, saved report checksums across restarts, and a failure to create the report directory. [Measurement and reproduction](../mcp-bericht-comic-look.md) · [Retrieve a large report](mcp.md#large-reports)

## Architecture and build

The shared image, audio, and video engine is Rust. The Windows application wraps it with Tauri and WebView2. The CLI and MCP server use the same Rust engine, with FFmpeg and FFprobe for audio and video. Native codec dependencies handle the image formats. See the architecture notes for the codec paths, verification strategy, and directory layout. [Architecture decision](../technikempfehlung.md) · [Build guide](handbook.md#build-and-test)

## OBS and PSD development handover

The first video probes covered MKV and fragmented MP4, H.264/AAC and VP9/Opus export, and track selection verified by decoded frequencies. The Photoshop probes exercised a merged RGBA8 composite, a channel beyond the required components, a placeholder, and an absent merged data section. Later Windows acceptance used a real finalized OBS Hybrid MP4 and verifiable PSD composite references. The current CLI and app provide the integrated workflows. [Handover and acceptance evidence](../uebergabe-video-und-psd.md) · [Windows guide](handbook.md)

## Project scope and contributions

FX Compress & Convert is a standalone local media converter. Windows is the desktop target, while the CLI and MCP server also support Linux. Lossless image optimization is the default. Presets, batch plans, reporting, and validation are shared by the entry points. The icon catalog is an optional workflow example. The original brief includes comparisons with Caesium, PNGGauntlet, and XnConvert and details the checks for each workstream. [Original project brief](../../uebergabe-bildkompression.md)

Check active worktrees and the shared Git state before modifying the project. Integrate changes to `main` through a pull request. Run the relevant local tests and start the full Windows/Linux workflow manually when needed. [Project instructions](../../AGENTS.md)
