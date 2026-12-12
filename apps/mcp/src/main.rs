mod access;
mod jobs;
mod report_file;

use anyhow::{Context, Result, bail, ensure};

use jobs::{DeliveryMode, Jobs, ReportArgs};
use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, Implementation, ServerCapabilities, ServerConfig},
    schemars, tool, tool_handler, tool_router,
    transport::stdio,
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::{path::PathBuf, sync::Arc};

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct MediaFile {
    /// Path to the media file relative to the source root.
    source: PathBuf,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct VideoTarget {
    /// Video path relative to the source root.
    source: PathBuf,
    /// File path relative to the output root. The .mp4 or .webm extension selects the container and codecs.
    destination: PathBuf,
    /// Absolute stream index from inspect_video. Required when the source has multiple audio tracks.
    audio_stream: Option<u32>,
    /// Maximum total file size in bytes. If no candidate fits, the report returns byte_limit_unmet.
    #[schemars(range(min = 1))]
    max_bytes: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct AudioTarget {
    /// Audio file path relative to the source root.
    source: PathBuf,
    /// File path relative to the output root. Choose .flac, .wav (PCM), .mp3, .m4a (AAC), or .opus.
    destination: PathBuf,
    /// Target bitrate in kbit/s for MP3, AAC or Opus. Choose 64, 96, 128 (default), 192 or 256. Omit for FLAC and WAV.
    #[schemars(extend("enum" = [64, 96, 128, 192, 256, null]))]
    bitrate_kbps: Option<u32>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct VideoBatchItem {
    /// Recording path relative to the source root.
    source: PathBuf,
    /// Absolute stream index from inspect_video for this recording.
    audio_stream_index: Option<u32>,
    /// Maximum total bytes for this recording's finished file.
    #[schemars(range(min = 1))]
    max_bytes: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct VideoBatchArgs {
    /// Destination folder relative to the configured output root. Use "." for the root itself.
    output_root: PathBuf,
    /// Common output container.
    #[schemars(with = "String", extend("enum" = ["mp4", "webm"]))]
    format: compression_core::video::batch::Format,
    /// Recordings in export order, with their individual audio track and upload limit.
    #[schemars(length(min = 1))]
    items: Vec<VideoBatchItem>,
}

#[derive(Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlanArgs {
    /// CLI recipe object, with schema_version 1 and a non-empty outputs array.
    #[schemars(extend("required" = ["schema_version", "outputs"], "properties" = {
        "schema_version": {"const": 1}, "outputs": {"type": "array", "minItems": 1, "items": {"type": "object"}}
    }))]
    recipe: Map<String, Value>,
    /// Individual image paths under the source root, in the requested order. Use either files or input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<PathBuf>", length(min = 1))]
    files: Option<Vec<PathBuf>>,
    /// Directory or ZIP under the source root. Use either input or files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "PathBuf")]
    input: Option<PathBuf>,
    /// Destination directory relative to the configured output root.
    output: PathBuf,
    /// record writes bildlieferung.json for a fresh export. check previews only repairs against an existing manifest.
    delivery_mode: Option<DeliveryMode>,
    /// Return a planning ID immediately. Poll get_plan_status for the reviewed plan.
    #[serde(default)]
    background: bool,
    /// Replan with the same recipe, input and output and verify earlier evidence.
    resume_job_id: Option<String>,
    /// Optional maximum number of compute threads for this batch.
    #[schemars(range(min = 1))]
    threads: Option<usize>,
    /// Optional RAM budget in MiB for this batch.
    #[schemars(range(min = 1))]
    ram_mib: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlanId {
    /// ID returned by plan_job in this server session.
    plan_id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct DeliveryPage {
    plan_id: String,
    offset: usize,
    #[schemars(range(min = 1, max = 100))]
    limit: Option<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct JobId {
    /// ID from run_job. Saved image status is available with the same grants after restart.
    job_id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ImageFiles {
    /// Individual image paths relative to the selected root.
    #[schemars(length(min = 1))]
    files: Vec<PathBuf>,
    /// Select the source root (default) or output root for inspecting exported files.
    #[serde(default)]
    root: ImageRoot,
}

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
enum ImageRoot {
    #[default]
    Source,
    Output,
}

#[derive(Clone)]
struct CompressionServer {
    jobs: Arc<Jobs>,
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl CompressionServer {
    async fn execute(
        &self,
        action: impl FnOnce(&Jobs) -> Result<Value> + Send + 'static,
    ) -> CallToolResult {
        let jobs = Arc::clone(&self.jobs);
        let result = tokio::task::spawn_blocking(move || action(&jobs))
            .await
            .context("MCP-Arbeitsschritt ausführen")
            .and_then(|result| result);
        match result {
            Ok(data) if data["mode"] == "blocked" => CallToolResult::structured_error(data),
            Ok(data) => CallToolResult::structured(data),
            Err(error) => CallToolResult::structured_error(compression_core::error_report(&error)),
        }
    }

    #[tool(
        description = "List supported image formats, recipe operations, available video and audio export profiles, and the configured roots.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_capabilities(&self, Parameters(_): Parameters<Empty>) -> CallToolResult {
        self.execute(Jobs::get_capabilities).await
    }

    #[tool(
        description = "Inspect a local video before export. Lists image dimensions, duration and the absolute indices of its audio streams.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn inspect_video(&self, Parameters(args): Parameters<MediaFile>) -> CallToolResult {
        self.execute(move |jobs| jobs.inspect_video(&args.source))
            .await
    }

    #[tool(
        description = "Plan a local video export to MP4 (H.264/AAC) or WebM (VP9/Opus) using the destination extension and selected audio stream, with optional max_bytes for the entire output file. Review the plan before passing its plan_id to run_job.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn plan_video(&self, Parameters(args): Parameters<VideoTarget>) -> CallToolResult {
        self.execute(move |jobs| {
            jobs.plan_video(
                &args.source,
                &args.destination,
                args.audio_stream,
                args.max_bytes,
            )
        })
        .await
    }

    #[tool(
        description = "Inspect an audio file under the source root. Returns codec, duration, sample rate, channel count and file size.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn inspect_audio(&self, Parameters(args): Parameters<MediaFile>) -> CallToolResult {
        self.execute(move |jobs| jobs.inspect_audio(&args.source))
            .await
    }

    #[tool(
        description = "Plan a local audio export to FLAC, WAV (PCM), MP3, M4A (AAC) or Ogg Opus. The destination extension selects the encoder. Review the plan before passing its plan_id to run_job.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn plan_audio(&self, Parameters(args): Parameters<AudioTarget>) -> CallToolResult {
        self.execute(move |jobs| {
            jobs.plan_audio(&args.source, &args.destination, args.bitrate_kbps)
        })
        .await
    }

    #[tool(
        description = "Plan a batch of OBS recordings as MP4 or WebM, with per-recording audio stream selection and maximum file size. Review each row's plan or error before run_job.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn plan_video_batch(
        &self,
        Parameters(args): Parameters<VideoBatchArgs>,
    ) -> CallToolResult {
        self.execute(move |jobs| jobs.plan_video_batch(args)).await
    }

    #[tool(
        description = "Preview an image recipe. Use background=true for large batches. Large plans return a summary and get_plan_page cursor. For explicit recovery repeat the request with resume_job_id and review conflicts. Optional threads and ram_mib constrain this batch. delivery_mode=record creates a manifest on export. delivery_mode=check reads that manifest and previews repairs. Review the repair rows before run_job."
    )]
    async fn plan_job(&self, Parameters(args): Parameters<PlanArgs>) -> CallToolResult {
        let service = Arc::clone(&self.jobs);
        self.execute(move |_| service.submit(args)).await
    }

    #[tool(
        description = "Poll background planning. Wait for ready, inspect the summary and pages before run_job."
    )]
    async fn get_plan_status(
        &self,
        Parameters(args): Parameters<jobs::PlanningId>,
    ) -> CallToolResult {
        self.execute(move |jobs| jobs.planning_status(&args.planning_id))
            .await
    }

    #[tool(
        description = "Read output and omitted rows of a pending image plan in order. Follow next_offset until null."
    )]
    async fn get_plan_page(&self, Parameters(args): Parameters<DeliveryPage>) -> CallToolResult {
        self.execute(move |jobs| jobs.plan_page(&args.plan_id, args.offset, args.limit))
            .await
    }

    #[tool(
        description = "List saved image jobs for these exact roots, newest first. Resume only by explicitly replanning with resume_job_id."
    )]
    async fn list_jobs(&self, Parameters(args): Parameters<jobs::HistoryArgs>) -> CallToolResult {
        self.execute(move |jobs| jobs.history(args)).await
    }

    #[tool(
        description = "Check read access and perform a temporary write probe under the output grant."
    )]
    async fn check_access(&self, Parameters(_): Parameters<Empty>) -> CallToolResult {
        self.execute(Jobs::check_access).await
    }

    #[tool(
        description = "Read the next page of a previously checked delivery's repair plan before approving it.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_delivery_page(
        &self,
        Parameters(args): Parameters<DeliveryPage>,
    ) -> CallToolResult {
        self.execute(move |jobs| jobs.delivery_page(&args.plan_id, args.offset, args.limit))
            .await
    }

    #[tool(
        description = "Execute the reviewed export or explicitly approve a delivery repair plan. Repair replaces only previously checked affected outputs. Returns a job ID for progress and reporting."
    )]
    async fn run_job(&self, Parameters(args): Parameters<PlanId>) -> CallToolResult {
        self.execute(move |jobs| jobs.run_job(&args.plan_id)).await
    }

    #[tool(
        description = "Read the job state and its completed and total output counts.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_job_status(&self, Parameters(args): Parameters<JobId>) -> CallToolResult {
        self.execute(move |jobs| jobs.get_job_status(&args.job_id))
            .await
    }

    #[tool(
        description = "Get a finished export's summary and saved native JSON report path and SHA-256. Small reports are included inline by default. For large reports use view=page and follow next_offset to read the output rows.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_report(&self, Parameters(args): Parameters<ReportArgs>) -> CallToolResult {
        self.execute(move |jobs| jobs.get_report(&args)).await
    }

    #[tool(
        description = "Request cancellation of a running job. Completed outputs remain available."
    )]
    async fn cancel_job(&self, Parameters(args): Parameters<JobId>) -> CallToolResult {
        self.execute(move |jobs| jobs.cancel_job(&args.job_id))
            .await
    }

    #[tool(
        description = "Inspect image files under the selected root, returning dimensions, format properties and SHA-256.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn check_images(&self, Parameters(args): Parameters<ImageFiles>) -> CallToolResult {
        self.execute(move |jobs| jobs.check_images(args.files, args.root == ImageRoot::Output))
            .await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for CompressionServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(env!("CARGO_PKG_NAME"), compression_core::VERSION))
            .with_instructions("Plan image exports with plan_job, video exports with plan_video or plan_video_batch and audio exports with plan_audio. Review the destinations before calling run_job, then poll get_job_status and retrieve get_report. Paths are confined to the configured roots.")
    }
}

const USAGE: &str = "compression-mcp --source-root <directory> --output-root <directory>";

fn roots() -> Result<Option<(PathBuf, PathBuf)>> {
    let mut args = std::env::args_os().skip(1);
    let mut source = None;
    let mut output = None;
    while let Some(flag) = args.next() {
        let root = match flag.to_str() {
            Some("--source-root") => &mut source,
            Some("--output-root") => &mut output,
            Some("--help" | "-h") => {
                println!("{USAGE}");
                return Ok(None);
            }
            _ => bail!("Unbekanntes Argument {flag:?}. Aufruf: {USAGE}"),
        };
        ensure!(root.is_none(), "Argument {flag:?} mehrfach angegeben");
        let path = args
            .next()
            .with_context(|| format!("Verzeichnis für {flag:?} fehlt"))?;
        ensure!(!path.is_empty(), "Verzeichnis für {flag:?} fehlt");
        *root = Some(PathBuf::from(path));
    }
    Ok(Some((source.context(USAGE)?, output.context(USAGE)?)))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let Some((source, output)) = roots()? else {
        return Ok(());
    };
    let jobs = Arc::new(Jobs::new(source, output)?);
    let server = CompressionServer {
        jobs: Arc::clone(&jobs),
        tool_router: CompressionServer::tool_router(),
    };
    let result = server.serve(stdio()).await?.waiting().await;
    jobs.shutdown();
    if let rmcp::service::QuitReason::JoinError(error) = result? {
        return Err(error.into());
    }
    Ok(())
}
