# Database migrations

Keep migrations versioned and explicit for each supported database dialect. PostgreSQL is the reference implementation. Add integration tests for each database engine before declaring that dialect supported. Never edit an already-applied migration; add a forward or corrective migration instead.
