# Technology decisions

Status: approved baseline; implementation details remain subject to dependency review and CI verification.

| Area | Decision | Rationale / constraint |
|---|---|---|
| Core backend | Rust stable, Cargo workspace | Strong type system and memory safety for a financial domain |
| HTTP framework | Axum + Tokio | Async HTTP stack with explicit application boundaries |
| SQL access | SQLx | Async SQL access; dialect-specific migrations and integration tests are mandatory |
| Money | rust_decimal::Decimal | Exact decimal arithmetic; no binary floating point for accounting amounts |
| MCP server | Go + official MCP Go SDK | Dedicated protocol adapter, separate from Rust domain logic |
| Web | React + TypeScript | Browser-based administration and accounting workflows |
| Android | React Native + Expo | Mobile inventory, asset lookup, custody, and offline capture |
| Database | PostgreSQL reference; SQLite/MySQL additional targets | Portability must be proven per dialect |
| API | REST + OpenAPI 3.x | Stable contract consumed by web, mobile, and MCP adapter |
| Deployment | On-premises Linux | Data control and local deployment requirements |

## Non-negotiable boundaries

1. Rust owns all business rules and authoritative state transitions.
2. Go MCP server calls the Rust backend API; it does not query the database directly.
3. REST and MCP transports must enforce the same identity, authorization, branch scope, approvals, and audit requirements.
4. Monetary values use exact decimal representations end-to-end, including SQL NUMERIC/DECIMAL columns.
5. Do not claim a database dialect is supported until its migrations and integration tests pass.
6. Do not treat scaffold files as production-ready implementation.