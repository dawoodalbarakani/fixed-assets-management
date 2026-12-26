# Go MCP server

The MCP server is a separate Go service using the official SDK: `github.com/modelcontextprotocol/go-sdk/mcp`.

## Responsibilities

- Expose approved EFAM capabilities to MCP clients.
- Support stdio for local integrations and Streamable HTTP for network integrations, subject to deployment and authentication configuration.
- Call the Rust backend through its authenticated REST/service boundary.
- Reuse backend authorization, branch scoping, validation, approval workflows, and audit controls.

## Explicit boundaries

- The MCP server is an adapter, not a second implementation of EFAM business logic.
- It must not connect directly to the application database.
- It must not bypass backend permissions or approval workflows.
- Begin with read-only queries and previews. Sensitive write workflows require explicit authorization and approval.
- Record MCP client identity, user context, requested tool, branch scope, and outcome in audit logs without logging secrets.

## Planned Go layout

- `cmd/mcp-server/` — process entry point.
- `internal/server/` — MCP server setup and transport configuration.
- `internal/tools/` — tool definitions and backend client calls.
- `internal/backend/` — authenticated Rust API client.
- `internal/config/` — environment-based configuration.

The server is scaffold documentation only until implementation and protocol-level tests are added.