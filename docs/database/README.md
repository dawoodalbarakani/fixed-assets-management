# Database design

Document the logical schema, constraints, indexes, and migration strategy here. Use UUID identifiers where appropriate, NUMERIC/DECIMAL for financial amounts, optimistic concurrency for mutable records, and append-only history for posted transactions.

Every supported database engine needs its own migration path and integration test coverage. Do not claim cross-database support based solely on compiling repository interfaces.
