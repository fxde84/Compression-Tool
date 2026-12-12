use serde_json::{Value, json};

/// Codec and recipe capabilities shared by the CLI and the local MCP server.
pub fn capabilities() -> Value {
    let mut result = json!({
        "schema_version": 1, "commands": ["capabilities", "plan", "run", "video", "delivery", "audio"],
        "batch_performance": {
            "automatic": true, "limits": ["threads", "ram_mib"], "ram_unit_bytes": 1_048_576,
            "plan_fields": ["performance", "inputs[].estimated_ram_bytes"],
            "report_fields": ["performance.peak_active_inputs", "performance.peak_reserved_bytes"]
        },
        "operations": ["copy_original", "edit_copyright", "optimize_png_lossless", "optimize_jpeg_lossless", "optimize_webp_lossless", "reencode_webp_lossy", "convert_png_to_webp_lossless", "convert_png_to_webp_lossy", "resize_to_png_lossless", "resize_to_tiff_lossless", "resize_to_avif_lossless", "resize_to_avif_lossy", "resize_to_heic_lossless", "resize_to_heic_lossy", "resize_to_gif_lossless", "resize_to_gif_lossy", "resize_to_jxl_lossless", "archive_jpeg_to_jxl", "restore_jpeg_from_jxl", "resize_to_jpeg_lossy", "resize_to_webp_lossless", "resize_to_webp_lossy"], "presets": ["fast", "fast_rgba", "adaptive", "thorough", "smallest_pixel_exact", "smallest_pixel_exact_rgba", "webp_max_lossless"],
        "png": {"lossless_search_presets": ["adaptive", "smallest_pixel_exact", "smallest_pixel_exact_rgba"], "exact_palette_max_rgba_values": 256, "require_rgba_preset": "smallest_pixel_exact_rgba", "require_rgba_presets": ["fast_rgba", "smallest_pixel_exact_rgba"]},
        "codecs": {"optimize_png_lossless": "oxipng 10.2.1", "optimize_jpeg_lossless": "libjpeg-turbo (turbojpeg 1.5.1)", "optimize_webp_lossless": "libwebp", "reencode_webp_lossy": "libwebp", "convert_png_to_webp_lossless": "libwebp", "convert_png_to_webp_lossy": "libwebp", "resize_to_png_lossless": "oxipng 10.2.1", "resize_to_avif_lossless": "libavif/libaom", "resize_to_avif_lossy": "libavif/libaom", "resize_to_heic_lossless": "heifer-hevc-enc", "resize_to_heic_lossy": "heifer-hevc-enc", "resize_to_gif_lossless": "gif/weezl", "resize_to_gif_lossy": "gif/weezl", "resize_to_jxl_lossless": "libjxl", "archive_jpeg_to_jxl": "libjxl", "restore_jpeg_from_jxl": "libjxl", "resize_to_tiff_lossless": "tiff 0.11.3 (Deflate)", "resize_to_jpeg_lossy": "libjpeg-turbo (turbojpeg 1.5.1)", "resize_to_webp_lossless": "libwebp", "resize_to_webp_lossy": "libwebp"},
        "copyright": {"formats": ["jpeg", "png", "webp"], "modes": ["fill_missing", "replace"], "default_mode": "fill_missing"},
        "webp": {"animated": false, "png_sources": ["Rgb8", "Rgba8"], "metadata": ["ICC", "EXIF", "XMP"], "default_mode": "lossless", "lossless_exact": true, "webp_max_lossless": {"candidates": crate::webp_image::SETTINGS, "report_field": "webp_selection", "lossless_only": true}, "lossy_quality": {"min": 0, "max": 100}},
        "resize": {
            "command_option": "--job", "source_formats": ["png", "jpeg", "webp", "tiff", "heic", "gif", "psd"],
            "jxl": {"bit_depths": [8,16], "lossless": true, "alpha_lossless": true, "icc": true, "exif": true, "xmp": true, "reversible_jpeg": true},
            "gif": {"animated": true, "animation_output_formats": ["gif"], "max_palette_entries": 256, "alpha": "binary", "delay_unit": "centiseconds", "repeat": "absent_infinite_or_finite", "icc": "rgb", "xmp": true, "lossy_quality": {"min": 0, "max": 100}},
            "heic": {"input_only": false, "lossless_default": true, "lossy_quality": {"min": 0, "max": 100}, "alpha_lossless": true, "bit_depths": [8], "single_primary_image": true, "sdr": true, "container_orientation": true, "icc": true, "exif": true, "xmp": true},
            "output_formats": ["png", "jpeg", "webp", "tiff", "avif", "heic", "jxl", "gif"], "size_modes": ["original", "percent", "width", "height", "box", "short_edge", "long_edge"],
            "png_16bit": {"source_color_types": ["Grayscale", "GrayscaleAlpha", "Rgb", "Rgba"], "output_formats": ["png", "tiff", "jxl"], "output_bit_depth": 16},
            "avif": {"output_only": true, "animated": false, "bit_depths": [8], "lossless_default": true, "lossy_quality": {"min": 0, "max": 100}, "alpha_lossless": true, "max_axis": 32768},
            "tiff": {"pages": 1, "bit_depths": [8, 16], "color": ["gray", "gray_alpha", "rgb", "rgba"], "alpha": "unassociated", "write_compression": "deflate", "orientation": true, "icc": true, "xmp": true, "exif_copy": false},
            "jpeg_quality": {"min": 1, "max": 100}, "max_jpeg_axis": 65500,
            "box_fits": ["contain", "pad", "crop", "stretch"], "default_fit": "contain",
            "allow_upscale": false, "resampling": ["smooth", "nearest", "lanczos3"], "default_resampling": "smooth",
            "working_color_space": "linear_srgb", "resizer": "fast_image_resize 6.2.0",
            "exif": {"orientations": [1, 2, 3, 4, 5, 6, 7, 8], "orientation_action": "apply_before_resize", "output_exif": "omit_by_default"},
            "metadata": {"per_output": true, "default": {"exif": false, "xmp": false}, "xmp_conflict": {"default": "error", "values": ["error", "prefer_native", "prefer_tag_700"]}, "xmp_conflict_details": true, "source_orientation_priority": ["exif", "xmp"], "retained_orientation": 1, "jpeg_extended_xmp": true, "reads_exif_xmp_tag_700": true, "merges_native_and_exif_xmp": true, "max_xmp_bytes": 8388608},
            "icc": {"engine": "Little CMS 2", "color_spaces": ["RGB", "GRAY"], "versions": [2, 4], "working_color_spaces": ["linear_profile_channels", "cie_xyz_d50"], "intent": "relative_colorimetric", "gray_webp_output": "srgb"},
            "max_axis": 65535, "max_rgba_bytes": 134217728, "max_convolution_intermediate_bytes": 268435456
        },
        "default_preset": "fast", "on_conflict": "skip", "codec": "oxipng 10.2.1",
        "output_size_limit": {"field": "max_bytes", "unit": "bytes", "min": 1,
            "output_formats": ["jpeg", "webp"], "mode": "lossy",
            "min_quality_field": "min_quality", "min_quality_default": {"jpeg": 1, "webp": 0},
            "max_quality_field": "quality", "max_quality_default": 100,
            "includes_metadata": true, "changes_dimensions": false},
        "recipe": {"schema_version": 1, "input": ["folder","zip","files"], "recursive": true, "preserve_folders_default": true, "use_input_folder_default": false, "skip_if_larger_default": false, "name_tokens": ["name","folder","format","width","height","original_width","original_height","index","date","time","batch_title","title","capture_date","capture_time","created_date","accessed_date","size_bytes","size_kb","size_auto"], "export_clock": "UTC", "file_date_clock": "UTC", "size_unit_base": 1000, "missing_title": ["original_name","text","index"], "missing_title_default": "original_name"},
        "batch": {"progress_option": "--progress", "progress_stream": "stderr", "cancel": "ctrl_c", "cancelled_exit_code": 130, "reports_blocked_outputs": true,
            "original_actions": ["keep", "replace", "trash", "delete"], "default_original_action": "keep"},
        "max_input_bytes": 134217728, "max_decoded_bytes": 134217728
    });
    result["png"]["decoded_memory_limit"] = json!({
        "mode": "ram_budget", "operations": ["optimize_png_lossless", "check_image", "visual_preview"],
        "compressed_input_max_bytes": crate::png_image::MAX_BYTES
    });
    result["resize"]["png_source_memory_limit"] = json!("ram_budget");
    result["resize"]["psd"] = json!({
        "input_only": true, "version": 1, "color_mode": "rgb", "bit_depths": [8],
        "image": "merged_composite", "compression": ["raw", "packbits"], "icc": true,
        "max_axis": 30000, "output_formats": ["webp"], "recipe_default_format": "webp",
        "copy_original": true
    });
    let encoders = crate::media::probe_encoders();
    result["video"] = crate::video::describe_capabilities(&encoders);
    result["audio"] = crate::audio::describe_capabilities(&encoders);
    result["recipe"]["variant_conditions"] = json!({
        "field": "when", "match": "all",
        "source_formats": ["png", "jpeg", "webp", "tiff", "gif", "heic", "jxl", "psd"],
        "transparency": ["opaque", "transparent"],
        "minimum_display_pixels": ["min_width", "min_height"],
        "omissions_field": "omitted_variants"
    });
    result["resize"]["photo_edit"] = json!({
        "rotation": [0, 90, 180, 270], "clockwise": true, "crop": ["x", "y", "width", "height"],
        "order": ["rotate_then_crop", "crop_then_rotate"], "units": "pixels",
        "before_size": true, "after_display_orientation": true
    });
    result["recipe"]["series_crop"] = json!({
        "source_formats": ["png"], "same_display_dimensions": true,
        "padding_unit": "source_pixels_per_side", "max_padding": 32767,
        "alpha_rule": "greater_than_zero_at_native_precision",
        "bounds": "union_of_selected_sources", "all_transparent": "error",
        "plan_field": "resize.series_crop"
    });
    result["delivery"] = json!({
        "manifest_schema_version": 1,
        "default_manifest": crate::delivery::MANIFEST_NAME,
        "export_option": "--manifest",
        "commands": ["check", "repair"],
        "approval_option": "--approved-plan",
        "original_actions": ["keep"],
        "statuses": ["valid", "missing", "damaged", "outdated", "untracked", "obsolete", "omitted"],
        "repairable_statuses": ["missing", "damaged", "outdated"],
        "result_fields": ["repaired", "written", "reverified", "omitted"]
    });
    result
}
