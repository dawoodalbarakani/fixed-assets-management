import { useMemo, useState, type ReactNode } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { AlertCircle, ChevronLeft, ChevronRight, Plus, RefreshCw, Search, X } from 'lucide-react'
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Input } from '@/components/ui/primitives'
import { getAssets, getBranches, getCategories, registerAsset, type RegisterAssetInput } from '@/lib/api'

const today = () => new Date().toISOString().slice(0, 10)
const initialForm = (): RegisterAssetInput => ({
  asset_code: '', name: '', category_id: '', branch_id: '', acquisition_date: today(),
  available_for_use_date: today(), original_cost: '', transaction_currency: 'YER',
  residual_value: '0', useful_life_months: 60,
})

export function AssetRegisterPage() {
  const client = useQueryClient()
  const [offset, setOffset] = useState(0)
  const [search, setSearch] = useState('')
  const [showCreate, setShowCreate] = useState(false)
  const [form, setForm] = useState<RegisterAssetInput>(initialForm)
  const assets = useQuery({ queryKey: ['assets', offset], queryFn: ({ signal }) => getAssets(25, offset, signal) })
  const branches = useQuery({ queryKey: ['branches'], queryFn: ({ signal }) => getBranches(signal) })
  const categories = useQuery({ queryKey: ['asset-categories'], queryFn: ({ signal }) => getCategories(signal) })
  const create = useMutation({
    mutationFn: registerAsset,
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['assets'] })
      await client.invalidateQueries({ queryKey: ['asset-report'] })
      setForm(initialForm())
      setShowCreate(false)
    },
  })
  const filtered = useMemo(() => (assets.data?.items ?? []).filter(a =>
    (a.asset_code + ' ' + a.name + ' ' + a.status).toLowerCase().includes(search.toLowerCase())
  ), [assets.data, search])
  const set = <K extends keyof RegisterAssetInput>(key: K, value: RegisterAssetInput[K]) =>
    setForm(current => ({ ...current, [key]: value }))
  const canSubmit = !!form.asset_code.trim() && !!form.name.trim() && !!form.category_id &&
    !!form.branch_id && !!form.original_cost && Number(form.original_cost) > 0 &&
    Number(form.residual_value) >= 0 && Number(form.residual_value) < Number(form.original_cost) &&
    form.useful_life_months > 0 && form.available_for_use_date >= form.acquisition_date

  return <div className="space-y-6">
    <div className="flex flex-wrap items-end justify-between gap-3">
      <div>
        <div className="mb-2 text-xs font-medium uppercase tracking-widest text-primary">Asset management</div>
        <h1 className="text-2xl font-semibold tracking-tight">Asset register</h1>
        <p className="mt-1 text-sm text-muted-foreground">Register and review fixed assets within your authorized branch scope.</p>
      </div>
      <div className="flex gap-2">
        <Button variant="outline" onClick={() => assets.refetch()} disabled={assets.isFetching}><RefreshCw size={14} className={assets.isFetching ? 'animate-spin' : ''}/> Refresh</Button>
        <Button onClick={() => { setShowCreate(v => !v); create.reset() }}><Plus size={15}/> Register asset</Button>
      </div>
    </div>

    {showCreate && <Card>
      <CardHeader className="flex-row items-center justify-between">
        <div><CardTitle>Register a fixed asset</CardTitle><p className="mt-1 text-xs text-muted-foreground">The API validates permissions, branch scope and fixed-asset domain rules.</p></div>
        <Button variant="ghost" size="icon" aria-label="Close form" onClick={() => setShowCreate(false)}><X size={16}/></Button>
      </CardHeader>
      <CardContent>
        <form className="space-y-5" onSubmit={e => { e.preventDefault(); if (canSubmit) create.mutate(form) }}>
          <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
            <Field label="Asset code"><Input required maxLength={40} value={form.asset_code} onChange={e => set('asset_code', e.target.value)} placeholder="FA-0001"/></Field>
            <Field label="Asset name"><Input required maxLength={160} value={form.name} onChange={e => set('name', e.target.value)} placeholder="Office equipment"/></Field>
            <Field label="Category"><select required className="h-9 w-full rounded-md border bg-background px-3 text-sm" value={form.category_id} onChange={e => set('category_id', e.target.value)}><option value="">Select category</option>{(categories.data ?? []).map(x => <option key={x.id} value={x.id}>{x.code} · {x.name}</option>)}</select></Field>
            <Field label="Branch"><select required className="h-9 w-full rounded-md border bg-background px-3 text-sm" value={form.branch_id} onChange={e => set('branch_id', e.target.value)}><option value="">Select authorized branch</option>{(branches.data ?? []).map(x => <option key={x.id} value={x.id}>{x.code} · {x.name}</option>)}</select></Field>
            <Field label="Acquisition date"><Input required type="date" value={form.acquisition_date} onChange={e => set('acquisition_date', e.target.value)}/></Field>
            <Field label="Available for use"><Input required type="date" min={form.acquisition_date} value={form.available_for_use_date} onChange={e => set('available_for_use_date', e.target.value)}/></Field>
            <Field label="Original cost"><Input required type="number" min="0.0001" step="0.0001" value={form.original_cost} onChange={e => set('original_cost', e.target.value)} placeholder="0.00"/></Field>
            <Field label="Currency"><select className="h-9 w-full rounded-md border bg-background px-3 text-sm" value={form.transaction_currency} onChange={e => set('transaction_currency', e.target.value)}><option value="YER">YER · Yemeni Rial</option><option value="USD">USD · US Dollar</option><option value="SAR">SAR · Saudi Riyal</option></select></Field>
            <Field label="Residual value"><Input required type="number" min="0" step="0.0001" value={form.residual_value} onChange={e => set('residual_value', e.target.value)}/></Field>
            <Field label="Useful life (months)"><Input required type="number" min="1" max="1200" value={form.useful_life_months} onChange={e => set('useful_life_months', Number(e.target.value))}/></Field>
          </div>
          {(branches.isError || categories.isError) && <p className="text-xs text-destructive">Reference data could not be loaded. Refresh the page or check your branch access.</p>}
          {create.isError && <div role="alert" className="flex items-start gap-2 rounded-md border border-destructive/30 bg-destructive/5 p-3 text-sm text-destructive"><AlertCircle size={16} className="mt-0.5 shrink-0"/>{create.error.message}</div>}
          <div className="flex justify-end gap-2 border-t pt-4">
            <Button type="button" variant="outline" onClick={() => setShowCreate(false)}>Cancel</Button>
            <Button type="submit" disabled={!canSubmit || create.isPending || branches.isLoading || categories.isLoading}>{create.isPending ? 'Saving…' : 'Save asset'}</Button>
          </div>
        </form>
      </CardContent>
    </Card>}

    <Card>
      <CardHeader className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div><CardTitle>Registered assets</CardTitle><p className="mt-1 text-xs text-muted-foreground">{assets.data?.items.length ?? 0} records on this page · 25 per page</p></div>
        <div className="relative w-full sm:max-w-xs"><Search size={14} className="absolute left-3 top-2.5 text-muted-foreground"/><Input className="pl-8" placeholder="Search this page…" value={search} onChange={e => setSearch(e.target.value)}/></div>
      </CardHeader>
      <CardContent>
        <div className="overflow-x-auto">
          <table className="w-full min-w-[780px] text-left text-xs">
            <thead><tr className="border-b text-[10px] uppercase tracking-wider text-muted-foreground">{['Asset','Acquired','Useful life','Original cost','Currency','Status','Version'].map(x => <th key={x} className="px-3 py-3 font-medium first:pl-0">{x}</th>)}</tr></thead>
            <tbody>
              {filtered.map(a => <tr key={a.id} className="border-b last:border-0 hover:bg-muted/40">
                <td className="px-3 py-3 first:pl-0"><span className="block font-medium">{a.name}</span><span className="mt-0.5 block text-[10px] text-muted-foreground">{a.asset_code}</span></td>
                <td className="px-3 py-3 tabular-nums">{a.acquisition_date}</td><td className="px-3 py-3">{a.useful_life_months} months</td>
                <td className="px-3 py-3 text-right tabular-nums">{Number(a.original_cost).toLocaleString()}</td><td className="px-3 py-3">{a.transaction_currency}</td>
                <td className="px-3 py-3"><Badge tone={a.status === 'active' ? 'success' : a.status === 'under_maintenance' ? 'warning' : 'secondary'}>{a.status.replaceAll('_', ' ')}</Badge></td>
                <td className="px-3 py-3 tabular-nums">{a.version}</td>
              </tr>)}
              {!assets.isLoading && filtered.length === 0 && <tr><td colSpan={7} className="py-12 text-center text-muted-foreground">{search ? 'No assets match this search on the current page.' : 'No assets registered yet.'}</td></tr>}
            </tbody>
          </table>
        </div>
        {assets.isError && <div role="alert" className="mt-4 rounded-md border border-destructive/30 p-3 text-sm text-destructive">{assets.error.message}</div>}
        {assets.isLoading && <p className="py-10 text-center text-sm text-muted-foreground">Loading authorized asset records…</p>}
        <div className="mt-4 flex items-center justify-between border-t pt-4 text-xs text-muted-foreground">
          <span>Showing {assets.data?.items.length ?? 0} records · Offset {offset}</span>
          <div className="flex gap-2">
            <Button size="sm" variant="outline" disabled={offset === 0 || assets.isFetching} onClick={() => setOffset(v => Math.max(0, v - 25))}><ChevronLeft size={14}/> Previous</Button>
            <Button size="sm" variant="outline" disabled={(assets.data?.items.length ?? 0) < 25 || assets.isFetching} onClick={() => setOffset(v => v + 25)}>Next <ChevronRight size={14}/></Button>
          </div>
        </div>
      </CardContent>
    </Card>
    <p className="text-[11px] text-muted-foreground">Asset registration and branch-scoped listing use the existing API. Historical asset transactions are controlled by the backend; this screen does not expose destructive deletion or arbitrary edits.</p>
  </div>
}
function Field({label, children}:{label:string; children:ReactNode}) {
  return <label className="space-y-1.5 text-xs font-medium"><span className="block">{label}</span>{children}</label>
}