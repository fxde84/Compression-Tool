# FX Compress & Convert roadmap

[Deutsch](../../ROADMAP.md) · **English** · [Project overview](../../README.en.md) · [Releases](https://github.com/fxde84/FX-Compress-and-Convert/releases)

How small can a file get while keeping fine edges, readable text and the audio track you need? The next improvements aim to help you answer that question before you export.

| Order | Focus | Example |
| --- | --- | --- |
| [Up next](#up-next) | WebP, OBS and AVIF | Keep just the audio track you want in a recording |
| [Then](#then) | Image quality, video and audio | Find images with unexpected edge changes in a batch |
| [Later](#later) | Automatic selection and multiple outputs | Fit a clip, thumbnails and audio under one upload limit |

This is the current plan. Dates and release versions are still open. See the [release notes](https://github.com/fxde84/FX-Compress-and-Convert/releases) and [Windows guide](handbook.md) for features available today.

## Up next

### Smaller lossless WebP files

For a transparent logo, FX will try several settings and keep the smallest verified result. Every color and opacity value must match, even along soft edges. The export report will show how much space the extra processing saved.

### Export OBS recordings without re-encoding

Keep game audio and leave out the microphone track. When the video and selected audio are compatible with the MP4 output, FX will be able to copy both streams directly. If the file still exceeds your upload limit, you decide whether to allow re-encoding.

### Open AVIF images and set an output size limit

FX already exports AVIF. The first step is to open still AVIF images and convert them to formats such as PNG and WebP. The next step is a maximum file size for AVIF exports. If your settings leave the file too large, FX will show the smallest size it tested.

## Then

| Area | What you will be able to do |
| --- | --- |
| **Photos and graphics** | Compare JPEG and PNG settings for photos, screenshots and graphics. Save space on a photo while protecting small colored text in a graphic. |
| **Quality checks** | Mark important areas once and check them at several output sizes. Inspect whether a change at an edge appeared during resizing or compression. |
| **Video** | Open more AV1 and HEVC recordings, export AV1 and use compatible graphics hardware for faster encoding. Available options will depend on your device. |
| **Audio** | Save individual tracks from a recording, measure loudness and peaks, and adjust levels when needed. |

## Later

### Find suitable settings automatically

Choose the allowed formats, what to preserve and the maximum file size. FX will test suitable options and explain its choice. If none meets every requirement, you will see why.

### Create several outputs from one source

One job will be able to turn an OBS recording into a video with game audio, a separate microphone track and a silent video. Check each track and destination before starting.

### Set a size limit for the whole package

If an upload must fit within 25 MB, video, images and audio can share that limit. You choose which files must stay unchanged. For ZIP exports the finished archive size will count.

## Ideas under consideration

These ideas have no set order yet.

- Watched folders and shortcuts in Windows Explorer for recurring tasks
- Image recipes with mirroring, background colors, adjustable crop positions and watermarks
- More options for animated images, JPEG XL, video trimming and subtitles
- A preview of which files would change with new compression settings before exporting again
- Website images in multiple sizes with matching HTML examples

## What stays the same

Processing stays local. Lossless compression stays the default for images. Changes to dimensions, quality and audio tracks should be clear before you export.

[Suggest a feature or describe a use case](https://github.com/fxde84/FX-Compress-and-Convert/issues) · [Windows guide](handbook.md)
