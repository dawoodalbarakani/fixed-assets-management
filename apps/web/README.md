# EFAM Web

React + TypeScript executive dashboard for the Enterprise Fixed Asset Management platform.

## Development

```bash
npm install
npm run dev
npm run typecheck
npm run build
```

Set `VITE_API_BASE_URL` to the Rust API origin when the web client is served from a different origin. Configure the API's CORS allowlist for the web origin.

## Dashboard integration

The overview reads `GET /api/v1/reports/fixed-assets?as_of_date=YYYY-MM-DD&limit=100&offset=0` and sends the bearer token in the Authorization header. The report is branch-scoped by the backend. Monetary totals are kept separate by transaction currency; no FX aggregation is performed.

For this initial delivery, the user supplies an API bearer token and it is held in sessionStorage for the browser session. A production authentication flow should replace this temporary token-entry panel and should prefer secure, HttpOnly cookies where the deployment architecture supports them.

The asset list exports the currently loaded report page to CSV. The API's pagination metadata is shown so the UI does not imply that the first 100 rows are the entire register.
