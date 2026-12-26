# Architecture overview

## Decisions

- Modular monolith for the initial release; no microservices or Kubernetes requirement.
- Go + Gin backend, React + TypeScript web client, and React Native + Expo Android client.
- REST API under `/api/v1`, documented with OpenAPI 3.x.
- PostgreSQL is the reference production database. Additional engines (including SQLite and MySQL) require explicit dialect migrations and integration tests.
- An MCP server may expose approved application capabilities through the same application services; it is not a separate business-logic layer.
- On-premises deployment on Linux. Docker Compose may be used for packaging; Nginx may terminate TLS and route traffic.
- Single company with multiple branches, a unified general ledger, and branch/cost-centre dimensions.

## Core boundaries

Keep domain and application rules independent of Gin, SQL dialects, and MCP transport. HTTP handlers, MCP handlers, and background jobs should delegate to application services. Repository adapters own persistence concerns only.

## Accounting invariants

- Functional currency: YER.
- Preserve transaction currency, exchange rate, rate date/source, and functional-currency amounts.
- Use exact decimal arithmetic for monetary values.
- Posted journals and historical asset transactions are immutable; corrections use reversal/correction records.
- Financial and tax depreciation books remain separate.
- Imported opening balances must reconcile to the approved cutover trial balance before posting.
