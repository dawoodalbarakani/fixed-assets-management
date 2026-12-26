# Backend

Go + Gin modular monolith. PostgreSQL is the reference production database; other database engines are supported through dialect-aware migrations and repository adapters.

## Planned structure

- `cmd/` — executable entry points
- `internal/` — application modules, services, repositories, and transport handlers
- `pkg/` — small packages intentionally reusable outside the application
- `migrations/` — database-engine-specific migrations

Business rules belong in application/domain services, not HTTP handlers or database adapters. Use decimal/numeric types for monetary values; never use binary floating point for accounting amounts.
