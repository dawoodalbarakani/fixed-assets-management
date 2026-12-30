export type Asset = {
  id: string; asset_code: string; name: string; category: string; branch: string; status: string;
  acquisition_date: string; transaction_currency: string; original_cost: string | number;
  accumulated_depreciation: string | number; net_book_value: string | number; disposed_as_of_date: boolean;
}
export type CurrencyTotal = { currency: string; asset_count: number; original_cost: string | number; accumulated_depreciation: string | number; net_book_value: string | number }
export type AssetReport = { as_of_date: string; items: Asset[]; page_totals_by_currency: CurrencyTotal[]; total_count: number; limit: number; offset: number; valuation_basis: string }
const API_BASE = (import.meta.env.VITE_API_BASE_URL ?? '').replace(/\/$/, '')
export const getToken = () => sessionStorage.getItem('efam_access_token') ?? ''
export const setToken = (value: string) => sessionStorage.setItem('efam_access_token', value)
export const clearToken = () => sessionStorage.removeItem('efam_access_token')
export async function getAssetReport(params: { as_of_date?: string; limit?: number; offset?: number; branch_id?: string; category_id?: string; status?: string }, signal?: AbortSignal): Promise<AssetReport> {
  const query = new URLSearchParams()
  Object.entries(params).forEach(([key, value]) => { if (value !== undefined && value !== '') query.set(key, String(value)) })
  const response = await fetch(`${API_BASE}/api/v1/reports/fixed-assets?${query}`, {
    headers: { Authorization: `Bearer ${getToken()}`, Accept: 'application/json' }, signal,
  })
  if (!response.ok) {
    const body = await response.json().catch(() => null)
    throw new Error(body?.message ?? (response.status === 401 ? 'Your session has expired.' : `Request failed with status ${response.status}.`))
  }
  return response.json() as Promise<AssetReport>
}
