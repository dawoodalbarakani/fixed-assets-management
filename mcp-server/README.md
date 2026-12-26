# MCP server

Planned implementation: official Go SDK (`github.com/modelcontextprotocol/go-sdk/mcp`). Support stdio for local use and Streamable HTTP for network integration where appropriate.

MCP tools must call the same application services as the REST API. They must not access the database directly or bypass authentication, authorization, branch scoping, approvals, validation, or audit logging. Start with read-only tools and previews; sensitive write workflows require explicit authorization and approval.
