export type Asset = {
  id: string; asset_code: string; name: string; category: string; branch: string; status: string;
  acquisition_date: string; transaction_currency: string; original_cost: string | number;
  accumulated_depreciation: string | number; net_book_value: string | number; disposed_as_of_date: boolean;
}
export type RegisteredAsset = {
  id: string; asset_code: string; name: string; category_id: string; branch_id: string;
  acquisition_date: string; available_for_use_date: string; original_cost: string | number;
  transaction_currency: string; residual_value: string | number; useful_life_months: number;
  status: 'draft' | 'active' | 'under_maintenance' | 'disposed' | 'written_off'; version: number;
}
export type AssetPage = { items: RegisteredAsset[]; limit: number; offset: number }
export type MasterData = { id: string; code: string; name: string }
export type RegisterAssetInput = {
  asset_code: string; name: string; category_id: string; branch_id: string;
  acquisition_date: string; available_for_use_date: string; original_cost: string;
  transaction_currency: string; residual_value: string; useful_life_months: number;
}
export type CurrencyTotal = { currency: string; asset_count: number; original_cost: string | number; accumulated_depreciation: string | number; net_book_value: string | number }
export type AssetReport = { as_of_date: string; items: Asset[]; page_totals_by_currency: CurrencyTotal[]; total_count: number; limit: number; offset: number; valuation_basis: string }
const API_BASE = (import.meta.env.VITE_API_BASE_URL ?? '').replace(/\/$/, '')
export const getToken = () => sessionStorage.getItem('efam_access_token') ?? ''
export const setToken = (value: string) => sessionStorage.setItem('efam_access_token', value)
export const clearToken = () => sessionStorage.removeItem('efam_access_token')
async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const response = await fetch(`${API_BASE}${path}`, {
    ...init,
    headers: {
      Accept: 'application/json',
      ...(init.body ? { 'Content-Type': 'application/json' } : {}),
      ...(getToken() ? { Authorization: `Bearer ${getToken()}` } : {}),
      ...init.headers,
    },
  })
  if (!response.ok) {
    const body = await response.json().catch(() => null)
    throw new Error(body?.message ?? (response.status === 401 ? 'Your session has expired. Sign in again.' : response.status === 403 ? 'Your role or branch access does not permit this action.' : `Request failed with status ${response.status}.`))
  }
  if (response.status === 204) return undefined as T
  return response.json() as Promise<T>
}
export const getAssets = (limit = 25, offset = 0, signal?: AbortSignal) =>
  request<AssetPage>(`/api/v1/assets?limit=${limit}&offset=${offset}`, { signal })
export const getBranches = (signal?: AbortSignal) => request<MasterData[]>('/api/v1/branches', { signal })
export const getCategories = (signal?: AbortSignal) => request<MasterData[]>('/api/v1/asset-categories', { signal })
export const registerAsset = (input: RegisterAssetInput) =>
  request<RegisteredAsset>('/api/v1/assets', { method: 'POST', body: JSON.stringify(input) })
export async function getAssetReport(params: { as_of_date?: string; limit?: number; offset?: number; branch_id?: string; category_id?: string; status?: string }, signal?: AbortSignal): Promise<AssetReport> {
  const query = new URLSearchParams()
  Object.entries(params).forEach(([key, value]) => { if (value !== undefined && value !== '') query.set(key, String(value)) })
  return request<AssetReport>(`/api/v1/reports/fixed-assets?${query}`, { signal })
}
export type LoginResponse = { access_token: string; token_type: 'Bearer'; expires_in: number; user: { id: string; username: string; role: string } }
export const login = (username: string, password: string) =>
  fetch(`${API_BASE}/api/v1/auth/login`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
    body: JSON.stringify({ username, password }),
  }).then(async response => {
    if (!response.ok) {
      const body = await response.json().catch(() => null)
      throw new Error(body?.message ?? 'Sign-in failed. Check your credentials and try again.')
    }
    return response.json() as Promise<LoginResponse>
  })

export type MasterDataInput = { code: string; name: string }
export type AdminMasterData = MasterData & { is_active: boolean }
export type CreatedMasterData = AdminMasterData
export const createBranch = (input: MasterDataInput) =>
  request<CreatedMasterData>('/api/v1/admin/branches', { method: 'POST', body: JSON.stringify(input) })
export const createCategory = (input: MasterDataInput) =>
  request<CreatedMasterData>('/api/v1/admin/asset-categories', { method: 'POST', body: JSON.stringify(input) })
export const setBranchActive = (id: string, is_active: boolean) =>
  request<void>(`/api/v1/admin/branches/${id}`, { method: 'PATCH', body: JSON.stringify({ is_active }) })
export const setCategoryActive = (id: string, is_active: boolean) =>
  request<void>(`/api/v1/admin/asset-categories/${id}`, { method: 'PATCH', body: JSON.stringify({ is_active }) })

export const getAdminBranches = (signal?: AbortSignal) => request<AdminMasterData[]>('/api/v1/admin/branches', { signal })
export const getAdminCategories = (signal?: AbortSignal) => request<AdminMasterData[]>('/api/v1/admin/asset-categories', { signal })

export type DepreciationPreviewItem = { asset_id: string; asset_code: string; asset_name: string; depreciation_amount_yer: string | number }
export type DepreciationPreview = { period_end: string; currency: 'YER'; item_count: number; total_depreciation_yer: string | number; items: DepreciationPreviewItem[] }
export type DepreciationBatchItem = { asset_id: string; run_id: string; journal_entry_id: string; amount_yer: string | number }
export type DepreciationBatch = { batch_id: string; period_end: string; currency: 'YER'; status: 'draft' | 'posted'; item_count: number; total_depreciation_yer: string | number; items: DepreciationBatchItem[] }
export type DepreciationBatchAction = { batch_id: string; status: 'posted' | 'cancelled'; item_count: number }
export const previewDepreciationBatch = (period_end: string, asset_ids: string[]) =>
  request<DepreciationPreview>('/api/v1/depreciation/batches/preview', { method: 'POST', body: JSON.stringify({ period_end, asset_ids }) })
export const createDepreciationBatch = (period_end: string, asset_ids: string[]) =>
  request<DepreciationBatch>('/api/v1/depreciation/batches', { method: 'POST', body: JSON.stringify({ period_end, asset_ids }) })
export const postDepreciationBatch = (batch_id: string) =>
  request<DepreciationBatchAction>(`/api/v1/depreciation/batches/${batch_id}/post`, { method: 'POST' })
export const cancelDepreciationBatch = (batch_id: string, reason: string) =>
  request<DepreciationBatchAction>(`/api/v1/depreciation/batches/${batch_id}/cancel`, { method: 'POST', body: JSON.stringify({ reason }) })
