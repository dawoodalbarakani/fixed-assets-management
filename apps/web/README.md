# EFAM Web — shadcn-admin based frontend

React 19 + TypeScript + Vite frontend rebuilt using the architecture and visual patterns of [satnaing/shadcn-admin](https://github.com/satnaing/shadcn-admin): Tailwind CSS 4, shadcn/ui-compatible primitives, Lucide icons, TanStack Router and TanStack Query.

## Local development

```bash
pnpm install
pnpm dev
pnpm build
```

Set `VITE_API_BASE_URL` to the Rust API origin when deployed separately, and configure the API CORS allowlist. The dashboard calls `GET /api/v1/reports/fixed-assets` with a bearer token; branch access remains enforced by the backend. Amounts remain grouped by transaction currency.

The current token gate is an integration scaffold using sessionStorage, not the final production authentication design. Replace it with the platform's secure session flow before production. Other modules have navigation and page foundations; their CRUD/API workflows are staged separately.
