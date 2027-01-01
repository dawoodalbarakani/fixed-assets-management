use chrono::NaiveDate;
use sqlx::{PgPool, Row, postgres::PgPoolOptions};
use uuid::Uuid;

struct PostedJournalFixture<'a> {
    pool: &'a PgPool,
    journal_id: Uuid,
    fiscal_period_id: Uuid,
    actor_id: Uuid,
    debit_account: Uuid,
    credit_account: Uuid,
    currency: &'a str,
    journal_date: NaiveDate,
}

async fn create_posted_journal(fixture: PostedJournalFixture<'_>) {
    let PostedJournalFixture {
        pool,
        journal_id,
        fiscal_period_id,
        actor_id,
        debit_account,
        credit_account,
        currency,
        journal_date,
    } = fixture;
    sqlx::query(
        "INSERT INTO gl_journal_entries
         (id, reference, description, journal_date, fiscal_period_id, currency, created_by)
         VALUES ($1,$2,'Depreciation register integration fixture',$3,$4,$5,$6)",
    )
    .bind(journal_id)
    .bind(format!("DEP-{}", journal_id.simple()))
    .bind(journal_date)
    .bind(fiscal_period_id)
    .bind(currency)
    .bind(actor_id)
    .execute(pool)
    .await
    .expect("insert depreciation journal");

    sqlx::query(
        "INSERT INTO gl_journal_lines
         (id, journal_entry_id, line_number, account_id, debit, credit,
          currency, transaction_debit, transaction_credit, exchange_rate)
         VALUES
         ($1,$2,1,$3,10,0,$4,10,0,1),
         ($5,$2,2,$6,0,10,$4,0,10,1)",
    )
    .bind(Uuid::new_v4())
    .bind(journal_id)
    .bind(debit_account)
    .bind(currency)
    .bind(Uuid::new_v4())
    .bind(credit_account)
    .execute(pool)
    .await
    .expect("insert balanced depreciation journal lines");

    sqlx::query("SELECT post_gl_journal_entry($1,$2)")
        .bind(journal_id)
        .bind(actor_id)
        .execute(pool)
        .await
        .expect("post depreciation journal");
}

#[tokio::test]
async fn depreciation_register_includes_only_posted_runs_and_groups_totals_by_currency() {
    let Ok(database_url) = std::env::var("TEST_DATABASE_URL") else {
        eprintln!("TEST_DATABASE_URL is not set; skipping depreciation register integration test");
        return;
    };
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&database_url)
        .await
        .expect("connect to PostgreSQL test database");

    sqlx::migrate!("../../migrations/postgres")
        .run(&pool)
        .await
        .expect("apply PostgreSQL migrations");

    let actor_id = Uuid::new_v4();
    let branch_id = Uuid::new_v4();
    let category_id = Uuid::new_v4();
    let yer_asset_id = Uuid::new_v4();
    let usd_asset_id = Uuid::new_v4();
    let period_id = Uuid::new_v4();
    let year =
        3000 + (u16::from_be_bytes([actor_id.as_bytes()[0], actor_id.as_bytes()[1]]) % 6000) as i32;
    let period_start = NaiveDate::from_ymd_opt(year, 1, 1).unwrap();
    let period_end = NaiveDate::from_ymd_opt(year, 12, 31).unwrap();
    let yer_jan_date = NaiveDate::from_ymd_opt(year, 1, 31).unwrap();
    let yer_feb_date = NaiveDate::from_ymd_opt(year, 2, 28).unwrap();
    let usd_jan_date = yer_jan_date;

    sqlx::query(
        "INSERT INTO users (id, username, password_hash, role)
         VALUES ($1,$2,'integration-test-hash','admin')",
    )
    .bind(actor_id)
    .bind(format!("depr-report-{}", actor_id.simple()))
    .execute(&pool)
    .await
    .expect("insert report test user");

    sqlx::query(
        "INSERT INTO branches (id, code, name) VALUES ($1,$2,'Depreciation Report Branch')",
    )
    .bind(branch_id)
    .bind(format!("DR-B-{}", branch_id.simple()))
    .execute(&pool)
    .await
    .expect("insert report test branch");

    sqlx::query(
        "INSERT INTO asset_categories (id, code, name)
         VALUES ($1,$2,'Depreciation Report Category')",
    )
    .bind(category_id)
    .bind(format!("DR-C-{}", category_id.simple()))
    .execute(&pool)
    .await
    .expect("insert report test category");

    for (asset_id, code, currency) in [
        (yer_asset_id, "DR-YER", "YER"),
        (usd_asset_id, "DR-USD", "USD"),
    ] {
        sqlx::query(
            "INSERT INTO assets
             (id, asset_code, name, category_id, branch_id, acquisition_date,
              available_for_use_date, original_cost, transaction_currency,
              residual_value, useful_life_months, status)
             VALUES ($1,$2,$3,$4,$5,$7,$7,1000,$6,0,48,'active')",
        )
        .bind(asset_id)
        .bind(format!("{code}-{}", asset_id.simple()))
        .bind(format!("{currency} Report Asset"))
        .bind(category_id)
        .bind(branch_id)
        .bind(currency)
        .bind(period_start)
        .execute(&pool)
        .await
        .expect("insert report test asset");
    }

    sqlx::query(
        "INSERT INTO gl_fiscal_periods (id, code, name, start_date, end_date)
         VALUES ($1,$2,'Depreciation Report FY',$3,$4)",
    )
    .bind(period_id)
    .bind(format!("DR-{}", &period_id.simple().to_string()[..12]))
    .bind(period_start)
    .bind(period_end)
    .execute(&pool)
    .await
    .expect("insert report fiscal period");

    let debit_account = Uuid::new_v4();
    let credit_account = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO gl_accounts (id, code, name, account_type)
         VALUES ($1,$2,'Report Debit','expense'), ($3,$4,'Report Credit','asset')",
    )
    .bind(debit_account)
    .bind(format!("DR-{}", &debit_account.simple().to_string()[..12]))
    .bind(credit_account)
    .bind(format!("CR-{}", &credit_account.simple().to_string()[..12]))
    .execute(&pool)
    .await
    .expect("insert report test accounts");

    let yer_jan_id = Uuid::new_v4();
    let yer_feb_id = Uuid::new_v4();
    let usd_jan_id = Uuid::new_v4();
    create_posted_journal(PostedJournalFixture {
        pool: &pool,
        journal_id: yer_jan_id,
        fiscal_period_id: period_id,
        actor_id,
        debit_account,
        credit_account,
        currency: "YER",
        journal_date: yer_jan_date,
    })
    .await;
    create_posted_journal(PostedJournalFixture {
        pool: &pool,
        journal_id: yer_feb_id,
        fiscal_period_id: period_id,
        actor_id,
        debit_account,
        credit_account,
        currency: "YER",
        journal_date: yer_feb_date,
    })
    .await;
    create_posted_journal(PostedJournalFixture {
        pool: &pool,
        journal_id: usd_jan_id,
        fiscal_period_id: period_id,
        actor_id,
        debit_account,
        credit_account,
        currency: "USD",
        journal_date: usd_jan_date,
    })
    .await;

    for (asset_id, journal_id, date, amount) in [
        (yer_asset_id, yer_jan_id, yer_jan_date, "10.0000"),
        (yer_asset_id, yer_feb_id, yer_feb_date, "20.0000"),
        (usd_asset_id, usd_jan_id, usd_jan_date, "5.0000"),
    ] {
        sqlx::query(
            "INSERT INTO asset_depreciation_runs
             (id, asset_id, depreciation_period_end, depreciation_amount, journal_entry_id, created_by)
             VALUES ($1,$2,$3,$4::NUMERIC,$5,$6)",
        )
        .bind(Uuid::new_v4())
        .bind(asset_id)
        .bind(date)
        .bind(amount)
        .bind(journal_id)
        .bind(actor_id)
        .execute(&pool)
        .await
        .expect("insert posted depreciation run");
    }

    let draft_journal_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO gl_journal_entries
         (id, reference, description, journal_date, fiscal_period_id, currency, created_by)
         VALUES ($1,'DR-DRAFT','Draft depreciation',$2,$3,'YER',$4)",
    )
    .bind(draft_journal_id)
    .bind(NaiveDate::from_ymd_opt(year, 3, 31).unwrap())
    .bind(period_id)
    .bind(actor_id)
    .execute(&pool)
    .await
    .expect("insert draft journal");
    sqlx::query(
        "INSERT INTO asset_depreciation_runs
         (id, asset_id, depreciation_period_end, depreciation_amount, journal_entry_id, created_by)
         VALUES ($1,$2,$3,30,$4,$5)",
    )
    .bind(Uuid::new_v4())
    .bind(yer_asset_id)
    .bind(NaiveDate::from_ymd_opt(year, 3, 31).unwrap())
    .bind(draft_journal_id)
    .bind(actor_id)
    .execute(&pool)
    .await
    .expect("insert draft depreciation run");

    let reversed_journal_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO gl_journal_entries
         (id, reference, description, journal_date, fiscal_period_id, currency,
          status, created_by, posted_by, posted_at)
         VALUES ($1,'DR-REVERSED','Reversed depreciation',$2,$3,'YER',
                 'reversed',$4,$4,NOW())",
    )
    .bind(reversed_journal_id)
    .bind(NaiveDate::from_ymd_opt(year, 4, 30).unwrap())
    .bind(period_id)
    .bind(actor_id)
    .execute(&pool)
    .await
    .expect("insert reversed journal fixture");
    sqlx::query(
        "INSERT INTO asset_depreciation_runs
         (id, asset_id, depreciation_period_end, depreciation_amount, journal_entry_id, created_by)
         VALUES ($1,$2,$3,40,$4,$5)",
    )
    .bind(Uuid::new_v4())
    .bind(yer_asset_id)
    .bind(NaiveDate::from_ymd_opt(year, 4, 30).unwrap())
    .bind(reversed_journal_id)
    .bind(actor_id)
    .execute(&pool)
    .await
    .expect("insert reversed depreciation run");

    let cancelled_journal_id = Uuid::new_v4();
    let cancelled_run_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO gl_journal_entries
         (id, reference, description, journal_date, fiscal_period_id, currency, status, created_by)
         VALUES ($1,'DR-VOIDED','Cancelled depreciation',$2,$3,'YER','voided',$4)",
    )
    .bind(cancelled_journal_id)
    .bind(NaiveDate::from_ymd_opt(year, 5, 31).unwrap())
    .bind(period_id)
    .bind(actor_id)
    .execute(&pool)
    .await
    .expect("insert voided journal fixture");
    sqlx::query(
        "INSERT INTO asset_depreciation_runs
         (id, asset_id, depreciation_period_end, depreciation_amount, journal_entry_id,
          created_by, cancelled_at, cancelled_by, cancellation_reason)
         VALUES ($1,$2,$3,50,$4,$5,NOW(),$5,'Integration test cancellation')",
    )
    .bind(cancelled_run_id)
    .bind(yer_asset_id)
    .bind(NaiveDate::from_ymd_opt(year, 5, 31).unwrap())
    .bind(cancelled_journal_id)
    .bind(actor_id)
    .execute(&pool)
    .await
    .expect("insert cancelled depreciation run");

    let page = sqlx::query(
        "SELECT r.depreciation_period_end, a.transaction_currency,
                r.depreciation_amount,
                COALESCE(cumulative.amount,0)::NUMERIC(20,4) AS cumulative_depreciation
         FROM asset_depreciation_runs r
         JOIN gl_journal_entries j ON j.id = r.journal_entry_id AND j.status = 'posted'
         JOIN assets a ON a.id = r.asset_id
         LEFT JOIN LATERAL (
             SELECT SUM(pr.depreciation_amount) AS amount
             FROM asset_depreciation_runs pr
             JOIN gl_journal_entries pj ON pj.id = pr.journal_entry_id AND pj.status = 'posted'
             WHERE pr.asset_id = r.asset_id
               AND pr.depreciation_period_end <= r.depreciation_period_end
               AND pr.cancelled_at IS NULL
         ) cumulative ON TRUE
         WHERE r.depreciation_period_end BETWEEN $1 AND $2
           AND r.cancelled_at IS NULL
         ORDER BY r.depreciation_period_end, a.transaction_currency
         LIMIT 1 OFFSET 0",
    )
    .bind(period_start)
    .bind(period_end)
    .fetch_all(&pool)
    .await
    .expect("query first report page");
    assert_eq!(page.len(), 1);

    let total_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::BIGINT
         FROM asset_depreciation_runs r
         JOIN gl_journal_entries j ON j.id = r.journal_entry_id AND j.status = 'posted'
         WHERE r.depreciation_period_end BETWEEN $1 AND $2
           AND r.cancelled_at IS NULL",
    )
    .bind(period_start)
    .bind(period_end)
    .fetch_one(&pool)
    .await
    .expect("count posted report rows");
    assert_eq!(
        total_count, 3,
        "draft, reversed, and cancelled runs are excluded"
    );

    let totals = sqlx::query(
        "SELECT a.transaction_currency, COUNT(*)::BIGINT AS run_count,
                SUM(r.depreciation_amount)::NUMERIC(20,4)::TEXT AS amount
         FROM asset_depreciation_runs r
         JOIN gl_journal_entries j ON j.id = r.journal_entry_id AND j.status = 'posted'
         JOIN assets a ON a.id = r.asset_id
         WHERE r.depreciation_period_end BETWEEN $1 AND $2
           AND r.cancelled_at IS NULL
         GROUP BY a.transaction_currency ORDER BY a.transaction_currency",
    )
    .bind(period_start)
    .bind(period_end)
    .fetch_all(&pool)
    .await
    .expect("query totals grouped by currency");
    assert_eq!(totals.len(), 2);
    assert_eq!(
        totals[0].get::<String, _>("transaction_currency").trim(),
        "USD"
    );
    assert_eq!(totals[0].get::<i64, _>("run_count"), 1);
    assert_eq!(totals[0].get::<String, _>("amount"), "5.0000");
    assert_eq!(
        totals[1].get::<String, _>("transaction_currency").trim(),
        "YER"
    );
    assert_eq!(totals[1].get::<i64, _>("run_count"), 2);
    assert_eq!(totals[1].get::<String, _>("amount"), "30.0000");

    let cumulative: String = sqlx::query_scalar::<_, String>(
        "SELECT SUM(r.depreciation_amount)::NUMERIC(20,4)::TEXT
         FROM asset_depreciation_runs r
         JOIN gl_journal_entries j ON j.id = r.journal_entry_id AND j.status = 'posted'
         WHERE r.asset_id = $1 AND r.depreciation_period_end <= $2
           AND r.cancelled_at IS NULL",
    )
    .bind(yer_asset_id)
    .bind(yer_feb_date)
    .fetch_one(&pool)
    .await
    .expect("calculate cumulative posted depreciation");
    assert_eq!(cumulative, "30.0000");

    pool.close().await;
}
