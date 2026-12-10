# Local MCP server

[Deutsch](../mcp.md) · **English** · [All English guides](README.md)

`compression-mcp` exposes local image, audio, and video operations over MCP via STDIO on Windows and Linux. A client starts the executable with a source folder and a destination folder that you grant it access to. The CLI and MCP programs are in the manually built platform artifacts. To build them locally, run `cargo build --release --locked -p compression-mcp -p compression-tool`.

## Connect a client

Create an existing source and output folder before starting the server. Use this example in a trusted project's `.codex/config.toml`, with the three paths set to your locations. On Linux use an absolute Linux path and the executable name `compression-mcp`. [MCP configuration reference](https://developers.openai.com/codex/mcp/)

```toml
[mcp_servers.bildkompression]
command = 'D:/Tools/FX-Compress-Convert/compression-mcp.exe'
args = ['--source-root', 'D:/Media/Source', '--output-root', 'D:/Media/Exports']
```

Start a fresh session in the configured project and call `get_capabilities`. Verify its `source_root` and `output_root`. Use paths relative to their corresponding roots for tools. If a folder changes, restart the server and recheck the grant with the same tool. `check_images` verifies reads and SHA-256. A small export into a test folder verifies writes. On Windows, check that the client can resolve the full paths and that the destination permits creating folders and files.

## Plan, export, and verify

- **Images**. Call `check_images` with `files` to inspect sources. Call `plan_job` with `recipe` (the JSON object), exactly one of `input` (folder or ZIP) and `files` (individual files), and `output`. Optional `threads` and `ram_mib` set resource limits. Review the paths, variants, settings, and workload in the plan.
- **Audio**. Call `inspect_audio` with `{"source":"Recordings/Intro.wav"}`. Then call `plan_audio` with `{"source":"Recordings/Intro.wav","destination":"Web/Intro.mp3","bitrate_kbps":96}`. Omit the bitrate for FLAC and WAV.
- **Video**. Call `inspect_video` with `{"source":"Recordings/Stream.mkv"}`. Use the absolute index of the chosen AAC track in `plan_video`. For example, `{"source":"Recordings/Stream.mkv","destination":"Web/Clip.webm","audio_stream":2,"max_bytes":25000000}`. `plan_video_batch` uses `output_root`, `format`, and `items` with per-recording `audio_stream_index` and optional `max_bytes`. [Supported formats and batch schema](cli.md#convert-obs-recordings)
- **Execute and track**. Pass the approved `plan_id` to `run_job`. Use the returned `job_id` with `get_job_status`, `cancel_job`, and `get_report`. Repeating `run_job` for the same plan ID returns the same run. The server keeps originals and skips occupied regular destinations. One export runs at a time per connection.
- **Delivery verification**. Set `delivery_mode` to `record` during the first image export. Later plan with `delivery_mode: "check"` and read additional entries with `get_delivery_page`. Only run the repair after reviewing the plan. [Delivery verification](delivery.md)

Tool schemas are available through `tools/list`. Successful calls return JSON in `structuredContent`. Inspect `isError` for a failed call and check the final job status independently because a completed request can report individual output errors. `get_capabilities` reports available codecs and presets. The `workload` details help estimate remaining work, including pending PNG optimizations.

## Large reports

Read the final status with `get_job_status`. When saving succeeds, `report_file` provides the path relative to the output root, byte count, and SHA-256. The file is stored as `.bildkompression-berichte/<job-id>-<sha256>.json`. It stays available after the MCP session ends.

- `get_report` with `view: "summary"` returns the counts. Standard responses also include the full report when the native JSON is up to 128 KiB.
- For output details, use `{"job_id":"…","view":"page","offset":0,"limit":50}`. Read `next_offset` for the next page until it is `null`. A page is limited to 100 rows and 128 KiB of native row JSON.
- If the report cannot be saved, `report_file_error` explains the cause and the in-session report remains available. In a new session, reopen the known file path.

## Example with an icon catalog

Use four 512 × 512 RGBA masters and the [four-size recipe](../../examples/icon-katalog.json). Plan with `input: "Master"` and a new output folder. Review all sixteen destinations, run the plan, and verify the actual dimensions, transparency, and source and output checksums. Compare `rgba16_sha256` at original size for decoded PNG pixels. Use the [master-copy recipe](../../examples/icon-katalog-original-und-kleingroessen.json) if you need byte-for-byte copies, and compare `output_sha256` with `plan.source_sha256`.

For a missing 128 px output, use the [128 px recipe](../../examples/icon-katalog-128.json) with one file and a new output folder. Check the planned target, run the plan, and verify the resulting image before adding it to the catalog.
