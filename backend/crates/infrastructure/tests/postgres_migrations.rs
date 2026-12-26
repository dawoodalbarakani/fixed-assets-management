use sqlx::{PgPool, postgres::PgPoolOptions};
use uuid::Uuid;

#[tokio::test]
async fn postgres_migrations_apply_and_protect_immutable_event_tables() {
    let Ok(database_url) = std::env::var("TEST_DATABASE_URL") else {
        eprintln!("TEST_DATABASE_URL is not set; skipping PostgreSQL migration integration test");
        return;
    };

    let pool: PgPool = PgPoolOptions::new()
        .max_connections(3)
        .connect(&database_url)
        .await
        .expect("connect to PostgreSQL test database");

    sqlx::migrate!("../../migrations/postgres")
        .run(&pool)
        .await
        .expect("apply all PostgreSQL migrations");

    let migration_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations WHERE success = TRUE")
            .fetch_one(&pool)
            .await
            .expect("read applied migration count");
    assert!(migration_count >= 7);

    let user_id = Uuid::new_v4();
    let branch_id = Uuid::new_v4();
    let category_id = Uuid::new_v4();
    let asset_id = Uuid::new_v4();
    let audit_id = Uuid::new_v4();
    let lifecycle_event_id = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO users (id, username, password_hash, role) VALUES ($1,$2,'test-hash','admin')",
    )
    .bind(user_id)
    .bind(format!("migration-test-{}", user_id.simple()))
    .execute(&pool)
    .await
    .expect("insert test user");

    sqlx::query("INSERT INTO branches (id, code, name) VALUES ($1,$2,'Migration Test Branch')")
        .bind(branch_id)
        .bind(format!("B-{}", branch_id.simple()))
        .execute(&pool)
        .await
        .expect("insert test branch");

    sqlx::query(
        "INSERT INTO asset_categories (id, code, name) VALUES ($1,$2,'Migration Test Category')",
    )
    .bind(category_id)
    .bind(format!("C-{}", category_id.simple()))
    .execute(&pool)
    .await
    .expect("insert test category");

    sqlx::query(
        "INSERT INTO assets
         (id, asset_code, name, category_id, branch_id, acquisition_date,
          available_for_use_date, original_cost, transaction_currency,
          residual_value, useful_life_months, status)
         VALUES ($1,$2,'Migration Test Asset',$3,$4,'2026-01-01','2026-01-01',
                 1000, 'YER', 100, 48, 'draft')",
    )
    .bind(asset_id)
    .bind(format!("A-{}", asset_id.simple()))
    .bind(category_id)
    .bind(branch_id)
    .execute(&pool)
    .await
    .expect("insert test asset");

    sqlx::query(
        "INSERT INTO user_branch_access (user_id, branch_id, granted_by) VALUES ($1,$2,$1)",
    )
    .bind(user_id)
    .bind(branch_id)
    .execute(&pool)
    .await
    .expect("insert branch grant");

    sqlx::query(
        "INSERT INTO audit_events (id, actor_user_id, action, target_type, target_id, details)
         VALUES ($1,$2,'test.created','asset',$3,'{}'::jsonb)",
    )
    .bind(audit_id)
    .bind(user_id)
    .bind(asset_id)
    .execute(&pool)
    .await
    .expect("insert audit event");

    let audit_mutation = sqlx::query("UPDATE audit_events SET action = 'tampered' WHERE id = $1")
        .bind(audit_id)
        .execute(&pool)
        .await;
    assert!(audit_mutation.is_err(), "audit events must be immutable");

    sqlx::query(
        "INSERT INTO asset_lifecycle_events
         (id, asset_id, actor_user_id, action, from_status, to_status,
          effective_date, reason, asset_version)
         VALUES ($1,$2,$3,'activate','draft','active','2026-01-02',
                 'Migration integration test',2)",
    )
    .bind(lifecycle_event_id)
    .bind(asset_id)
    .bind(user_id)
    .execute(&pool)
    .await
    .expect("insert lifecycle event");

    let lifecycle_mutation = sqlx::query("DELETE FROM asset_lifecycle_events WHERE id = $1")
        .bind(lifecycle_event_id)
        .execute(&pool)
        .await;
    assert!(
        lifecycle_mutation.is_err(),
        "asset lifecycle events must be immutable"
    );

    let cash_account = Uuid::new_v4();
    let clearing_account = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO gl_accounts (id, code, name, account_type) VALUES
         ($1, '1000', 'Cash', 'asset'), ($2, '3000', 'Opening Equity', 'equity')",
    )
    .bind(cash_account)
    .bind(clearing_account)
    .execute(&pool)
    .await
    .expect("insert general ledger accounts");

    let period_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO gl_fiscal_periods (id, code, name, start_date, end_date)
         VALUES ($1, 'FY2026', 'Fiscal Year 2026', '2026-01-01', '2026-12-31')",
    )
    .bind(period_id)
    .execute(&pool)
    .await
    .expect("insert fiscal period");

    let journal_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO gl_journal_entries
         (id, reference, description, journal_date, fiscal_period_id, currency, created_by)
         VALUES ($1, 'OPEN-001', 'Opening balances', '2026-01-02', $2, 'YER', $3)",
    )
    .bind(journal_id)
    .bind(period_id)
    .bind(user_id)
    .execute(&pool)
    .await
    .expect("create draft journal");

    sqlx::query(
        "INSERT INTO gl_journal_lines
         (id, journal_entry_id, line_number, account_id, debit, credit,
          currency, transaction_debit, transaction_credit, exchange_rate)
         VALUES
         ($1,$2,1,$3,1000,0,'YER',1000,0,1),
         ($4,$2,2,$5,0,1000,'YER',0,1000,1)",
    )
    .bind(Uuid::new_v4())
    .bind(journal_id)
    .bind(cash_account)
    .bind(Uuid::new_v4())
    .bind(clearing_account)
    .execute(&pool)
    .await
    .expect("insert balanced journal lines");

    sqlx::query("SELECT post_gl_journal_entry($1, $2)")
        .bind(journal_id)
        .bind(user_id)
        .execute(&pool)
        .await
        .expect("post balanced journal");

    let posted_mutation =
        sqlx::query("UPDATE gl_journal_entries SET description = 'tampered' WHERE id = $1")
            .bind(journal_id)
            .execute(&pool)
            .await;
    assert!(
        posted_mutation.is_err(),
        "posted journals must be immutable"
    );

    let unbalanced_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO gl_journal_entries
         (id, reference, description, journal_date, fiscal_period_id, currency, created_by)
         VALUES ($1, 'BAD-001', 'Unbalanced journal', '2026-01-03', $2, 'YER', $3)",
    )
    .bind(unbalanced_id)
    .bind(period_id)
    .bind(user_id)
    .execute(&pool)
    .await
    .expect("create unbalanced draft journal");
    sqlx::query(
        "INSERT INTO gl_journal_lines
         (id, journal_entry_id, line_number, account_id, debit, credit,
          currency, transaction_debit, transaction_credit, exchange_rate)
         VALUES ($1,$2,1,$3,500,0,'YER',500,0,1), ($4,$2,2,$5,0,400,'YER',0,400,1)",
    )
    .bind(Uuid::new_v4())
    .bind(unbalanced_id)
    .bind(cash_account)
    .bind(Uuid::new_v4())
    .bind(clearing_account)
    .execute(&pool)
    .await
    .expect("insert unbalanced draft lines");
    let unbalanced_post = sqlx::query("SELECT post_gl_journal_entry($1, $2)")
        .bind(unbalanced_id)
        .bind(user_id)
        .execute(&pool)
        .await;
    assert!(
        unbalanced_post.is_err(),
        "unbalanced journals must not post"
    );

    pool.close().await;
}
