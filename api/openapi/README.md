# OpenAPI specification

Store the OpenAPI 3.x contract here. Treat the specification as the API source of truth, keep request/response DTOs separate from persistence models, and validate the contract in CI.

The Rust Axum API is the canonical REST interface under `/api/v1`. The Go MCP server consumes this API; it does not expose an alternate business API or bypass backend authorization. Swagger UI should be generated or served from this specification.