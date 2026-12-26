# Asset Registry — initial domain contract

This increment establishes the first domain model and PostgreSQL reference schema.

## Registration invariants
- Asset code, name, and 3-character currency code are required.
- Original cost must be greater than zero; residual value must be non-negative and lower than cost.
- Useful life is expressed in months and must be greater than zero.
- Available-for-use date cannot precede acquisition date.
- Registration creates a Draft asset. Activation is a separate workflow.
- Monetary values use decimal arithmetic (rust_decimal / SQL NUMERIC).

## Scope and next increments
The first migration includes category and branch reference tables to make foreign-key ownership explicit. Before production, add company settings, departments, locations, cost centers, employee/custody links, append-only status history, attachments, and approval controls.

This is not yet a complete CRUD API or production migration set. The next step is the SQLx repository adapter, migrations runner, and authenticated, branch-scoped REST endpoints.
