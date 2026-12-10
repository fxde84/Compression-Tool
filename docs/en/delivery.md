# Verify and repair an image delivery

[Deutsch](../lieferpruefung.md) · **English** · [All English guides](README.md)

The verification manifest `bildlieferung.json` records relative output paths, source files or ZIP entries, and SHA-256 digests of the source, effective settings, and output. It includes the image engine version and outputs deliberately omitted by size rules. Keep the originals and the original output folder with its manifest.

## Windows app

1. In **Images**, choose the sources, recipe, and destination. Set the originals action to **Keep**. Enable **Save a verification manifest during export** and export to a folder without an existing manifest.
2. Later choose the same sources and destination and the recipe you want to apply now. Select **Check delivery**. Review the file status and the planned action for each variant.
3. Choose **Regenerate files** to apply the approved repair. If a source or destination changes between checking and repairing, check the delivery again. Identical encoded bytes can refresh the recorded verification without rewriting the image.

| Status | Meaning |
| --- | --- |
| Valid | Source, settings, and output match the manifest. The file stays in place. |
| Missing | The current recipe expects a file at a free path. Repair can generate it. |
| Damaged or changed | The output is recorded but its digest changed, even if it is still readable. |
| Out of date | The source, effective settings, or image engine changed. Repair uses the current plan. |
| Existing file outside the manifest | The file has no delivery record and is preserved. |
| Omitted from the current job | An older output has no target in the new plan. The file is preserved. |
| Intentionally omitted | A recorded size rule calls for no file. |

## CLI

Use PowerShell 7. Adjust the recipe, source, and destination paths. The first call creates the manifest. The second saves the repair plan. Review the plan before passing it to the third call.

```powershell
compression-tool run --recipe recipe.json --input Sources --output Delivery --manifest Delivery/bildlieferung.json
compression-tool delivery check --recipe recipe.json --input Sources --output Delivery | Set-Content -Encoding utf8NoBOM repair.json
compression-tool delivery repair --recipe recipe.json --input Sources --output Delivery --approved-plan repair.json
```

## MCP

`get_capabilities` lists the delivery modes. Use `delivery_mode: "record"` with `plan_job` on the initial export and `delivery_mode: "check"` for verification with the current recipe. The check returns `counts`, `repairable`, `entries`, and `plan_id`. Page through the results with `get_delivery_page` and `next_offset`. Run the approved plan through `run_job`, then inspect `get_job_status` and `get_report`.

The Windows and CLI tests verify a known delivery of sixteen images, deliberately remove or change three outputs, and compare the preserved hashes and timestamps of the other thirteen. The MCP test exercises verification in a separate session. [CLI test](../../tests/integration/lieferpruefung.py) · [MCP test](../../tests/integration/delivery_mcp.py)
