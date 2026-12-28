MCP bundle and registry entry. Not published anywhere yet.

Unpack the release archive of one platform, then:

    python packaging/mcp/build.py 2.1.3 <unpacked folder> out/ --platform win32

`out/` gets the `.mcpb` bundle and `server.json` with its sha256. Attach the bundle to the GitHub
release first: the registry entry points there. Then publish `server.json` with `mcp-publisher`
(GitHub sign-in by a member of the organisation). macOS bundles are arm64.

Formats followed:

- Bundle manifest 0.3: https://github.com/modelcontextprotocol/mcpb/blob/main/MANIFEST.md
- server.json 2025-12-11: https://static.modelcontextprotocol.io/schemas/2025-12-11/server.schema.json
- Registry rules for MCPB: https://github.com/modelcontextprotocol/registry/blob/main/docs/modelcontextprotocol-io/package-types.mdx
