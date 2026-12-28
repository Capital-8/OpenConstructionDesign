MCP bundle and registry entry. Not published anywhere yet.

Unpack the five release archives, then:

    python packaging/mcp/build.py 2.1.3 out/ --windows-x64 <dir> --linux-x64 <dir> \
        --linux-arm64 <dir> --macos-arm64 <dir> --macos-x64 <dir>

`out/` gets five `.mcpb` bundles and one `server.json` that lists them. Attach the bundles to the
GitHub release first: the registry entry points there. Then publish `server.json` with
`mcp-publisher` (GitHub sign-in by a member of the organisation). A bundle manifest names the system
but not the processor: take the bundle whose file name matches the machine.

Formats followed:

- Bundle manifest 0.3: https://github.com/modelcontextprotocol/mcpb/blob/main/MANIFEST.md
- server.json 2025-12-11: https://static.modelcontextprotocol.io/schemas/2025-12-11/server.schema.json
- Registry rules for MCPB: https://github.com/modelcontextprotocol/registry/blob/main/docs/modelcontextprotocol-io/package-types.mdx
