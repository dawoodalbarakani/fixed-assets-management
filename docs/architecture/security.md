# Security baseline

- Role-based access control with branch-level data scope.
- Enforce authorization in application services, not only in the UI or transport layer.
- Audit sensitive reads and all financial/asset state changes.
- Protect secrets and environment files; never commit credentials.
- Use TLS for network traffic, restricted file access, encrypted backups, session expiry, and rate limiting.
- Separate database administration from accounting approval responsibilities where operationally feasible.
- Require explicit approval for depreciation posting, journal posting, and final disposal workflows.
