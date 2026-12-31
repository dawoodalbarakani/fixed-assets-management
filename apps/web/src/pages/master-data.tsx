import { useMemo, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Building2, FolderTree, Plus, Search, ShieldAlert } from 'lucide-react'
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Input } from '@/components/ui/primitives'
import { createBranch, createCategory, getAdminBranches, getAdminCategories, setBranchActive, setCategoryActive } from '@/lib/api'

type Kind = 'branch' | 'category'
export function MasterDataPage({ kind }: { kind: Kind }) {
  const client = useQueryClient()
  const [code, setCode] = useState('')
  const [name, setName] = useState('')
  const [search, setSearch] = useState('')
  const [error, setError] = useState('')
  const branches = useQuery({ queryKey: ['branches'], queryFn: ({ signal }) => getAdminBranches(signal), enabled: kind === 'branch' })
  const categories = useQuery({ queryKey: ['categories'], queryFn: ({ signal }) => getAdminCategories(signal), enabled: kind === 'category' })
  const items = kind === 'branch' ? branches.data ?? [] : categories.data ?? []
  const mutation = useMutation({
    mutationFn: () => kind === 'branch' ? createBranch({ code, name }) : createCategory({ code, name }),
    onSuccess: async () => { setCode(''); setName(''); setError(''); await client.invalidateQueries({ queryKey: [kind === 'branch' ? 'branches' : 'categories'] }) },
    onError: (e: Error) => setError(e.message),
  })
  const toggle = useMutation({
    mutationFn: (item: { id: string; is_active: boolean }) => kind === 'branch' ? setBranchActive(item.id, !item.is_active) : setCategoryActive(item.id, !item.is_active),
    onSuccess: async () => { await client.invalidateQueries({ queryKey: [kind === 'branch' ? 'branches' : 'categories'] }) },
    onError: (e: Error) => setError(e.message),
  })
  const filtered = useMemo(() => items.filter(item => `${item.code} ${item.name}`.toLowerCase().includes(search.toLowerCase())), [items, search])
  const title = kind === 'branch' ? 'Locations & branches' : 'Asset categories'
  const Icon = kind === 'branch' ? Building2 : FolderTree
  return <div className="space-y-6">
    <div><div className="mb-2 text-xs font-medium uppercase tracking-widest text-primary">Master data management</div><h1 className="text-2xl font-semibold tracking-tight">{title}</h1><p className="mt-1 text-sm text-muted-foreground">Create, search, deactivate, and reactivate controlled reference records.</p></div>
    <div className="grid gap-5 xl:grid-cols-[minmax(0,1fr)_360px]">
      <Card><CardHeader className="flex-row items-center justify-between"><div><CardTitle>{title}</CardTitle><p className="mt-1 text-xs text-muted-foreground">{filtered.length} records · includes inactive records</p></div><div className="relative w-56"><Search size={14} className="absolute left-3 top-2.5 text-muted-foreground"/><Input className="pl-8" placeholder="Search code or name" value={search} onChange={e=>setSearch(e.target.value)}/></div></CardHeader><CardContent>
        {branches.isLoading || categories.isLoading ? <p className="py-12 text-center text-sm text-muted-foreground">Loading master data…</p> : branches.isError || categories.isError ? <div className="py-12 text-center text-sm text-destructive">Unable to load records. Check your session and permissions, then retry.</div> : filtered.length === 0 ? <p className="py-12 text-center text-sm text-muted-foreground">No active records match this search.</p> : <div className="overflow-x-auto"><table className="w-full min-w-[480px] text-left text-sm"><thead><tr className="border-b text-xs uppercase tracking-wider text-muted-foreground"><th className="py-3 pr-3">Code</th><th className="py-3 pr-3">Name</th><th className="py-3 pr-3">Status</th><th className="py-3 text-right">Action</th></tr></thead><tbody>{filtered.map(item=><tr key={item.id} className="border-b last:border-0"><td className="py-3 pr-3 font-mono text-xs">{item.code}</td><td className="py-3 pr-3 font-medium">{item.name}</td><td className="py-3 pr-3"><Badge tone={item.is_active ? 'success' : 'secondary'}>{item.is_active ? 'Active' : 'Inactive'}</Badge></td><td className="py-3 text-right"><Button size="sm" variant="outline" disabled={toggle.isPending} onClick={()=>{setError('');toggle.mutate(item)}}>{item.is_active ? 'Deactivate' : 'Reactivate'}</Button></td></tr>)}</tbody></table></div>}
      </CardContent></Card>
      <Card><CardHeader><div className="mb-2 grid size-9 place-items-center rounded-lg bg-primary/10 text-primary"><Icon size={18}/></div><CardTitle>Create {kind === 'branch' ? 'branch' : 'category'}</CardTitle><p className="mt-1 text-xs text-muted-foreground">Codes are normalized to uppercase. Duplicate codes are rejected by the database.</p></CardHeader><CardContent><form className="space-y-4" onSubmit={e=>{e.preventDefault();setError('');mutation.mutate()}}><div><label className="mb-1.5 block text-xs font-medium">Code</label><Input required maxLength={40} value={code} onChange={e=>setCode(e.target.value)} placeholder={kind === 'branch' ? 'e.g. SANA-A' : 'e.g. IT-EQUIP'}/></div><div><label className="mb-1.5 block text-xs font-medium">Name</label><Input required maxLength={160} value={name} onChange={e=>setName(e.target.value)} placeholder="Enter display name"/></div>{error&&<div role="alert" className="rounded-md border border-destructive/30 bg-destructive/5 p-3 text-xs text-destructive">{error}</div>}<Button className="w-full" disabled={mutation.isPending || !code.trim() || !name.trim()}><Plus size={15}/>{mutation.isPending?'Creating…':'Create record'}</Button></form><div className="mt-4 flex gap-2 rounded-lg bg-muted/60 p-3 text-xs text-muted-foreground"><ShieldAlert size={15} className="mt-0.5 shrink-0"/><span>Creation and deactivation require an administrator. Changes are persisted and audit-logged by the API.</span></div></CardContent></Card>
    </div>
  </div>
}
