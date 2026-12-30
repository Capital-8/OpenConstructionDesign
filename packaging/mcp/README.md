MCP bundles and registry entry.

`.github/workflows/publish-mcp.yml`, run by hand after a release is published, builds one `.mcpb`
per release archive with `build.py`, checks them, adds them to the release and publishes
`server.json` with `publish.py`. With `dry_run` (the default) it stops before any change.

A bundle runs `ddc mcp stdio` without the editor: a new project file in a folder the person
chooses. A manifest names the system but not the processor: take the bundle whose file name
matches the machine.

Formats followed:

- Bundle manifest 0.3: https://github.com/modelcontextprotocol/mcpb/blob/main/MANIFEST.md
- server.json 2025-12-11: https://static.modelcontextprotocol.io/schemas/2025-12-11/server.schema.json
- Registry rules for MCPB: https://github.com/modelcontextprotocol/registry/blob/main/docs/modelcontextprotocol-io/package-types.mdx

If a repeat stops with "another file of this name" after a broken upload, delete that `.mcpb`
from the release by hand and run again.
