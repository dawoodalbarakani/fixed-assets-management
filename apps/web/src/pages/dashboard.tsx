import { useMemo, useState, type ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Activity, ArrowDownRight, ArrowUpRight, CalendarDays, CircleDollarSign, Download, Package, RefreshCw, Wallet } from 'lucide-react'
import { Cell, Pie, PieChart, ResponsiveContainer, Tooltip } from 'recharts'
import { getAssetReport } from '@/lib/api'
import { formatDate, formatMoney } from '@/lib/utils'
import { Badge, Button, Card, CardContent, CardHeader, CardTitle } from '@/components/ui/primitives'
import { AssetTable } from '@/pages/asset-table'
import { TokenGate } from '@/pages/token-gate'

const colors=['#647eea','#91a4f0','#22a580','#e6ad4f','#a78bfa','#8b9bab']
export function DashboardPage(){
 const [asOf,setAsOf]=useState(new Date().toISOString().slice(0,10))
 const [currency,setCurrency]=useState('ALL')
 const query=useQuery({queryKey:['asset-report',asOf],queryFn:({signal})=>getAssetReport({as_of_date:asOf,limit:100,offset:0},signal),enabled:!!sessionStorage.getItem('efam_access_token'),retry:false})
 const report=query.data
 const totals=report?.page_totals_by_currency??[]
 const selected=currency==='ALL'?totals:totals.filter(t=>t.currency===currency)
 const count=selected.reduce((n,t)=>n+t.asset_count,0)
 const cost=selected.reduce((n,t)=>n+Number(t.original_cost),0)
 const depreciation=selected.reduce((n,t)=>n+Number(t.accumulated_depreciation),0)
 const nbv=selected.reduce((n,t)=>n+Number(t.net_book_value),0)
 const currencyCode=selected.length===1?selected[0].currency:''
 const categories=useMemo(()=>{const map=new Map<string,number>();(report?.items??[]).filter(a=>currency==='ALL'||a.transaction_currency===currency).forEach(a=>map.set(a.category,(map.get(a.category)??0)+Number(a.original_cost)));return [...map].map(([name,value])=>({name,value})).sort((a,b)=>b.value-a.value).slice(0,6)},[report,currency])
 if(!sessionStorage.getItem('efam_access_token'))return <TokenGate/>
 if(query.isError)return <div className="mx-auto max-w-xl py-20 text-center"><div className="mx-auto mb-4 grid size-12 place-items-center rounded-xl bg-destructive/10 text-destructive"><Activity/></div><h2 className="text-lg font-semibold">Could not load your asset portfolio</h2><p className="mt-2 text-sm text-muted-foreground">{query.error.message}</p><Button className="mt-5" onClick={()=>query.refetch()}><RefreshCw size={15}/> Try again</Button></div>
 return <div className="space-y-6">
  <div className="flex flex-col justify-between gap-4 sm:flex-row sm:items-end"><div><div className="mb-2 text-xs font-medium uppercase tracking-widest text-primary">Executive overview</div><h1 className="text-2xl font-semibold tracking-tight">Asset dashboard</h1><p className="mt-1 text-sm text-muted-foreground">A consolidated view of your organization's fixed asset position.</p></div><div className="flex flex-wrap items-center gap-2"><label className="flex h-9 items-center gap-2 rounded-md border bg-card px-3 text-sm"><CalendarDays size={15} className="text-muted-foreground"/><input aria-label="Valuation date" type="date" value={asOf} onChange={e=>setAsOf(e.target.value)} className="w-[125px] bg-transparent text-xs outline-none"/></label><Button variant="outline" onClick={()=>query.refetch()} disabled={query.isFetching}><RefreshCw size={14} className={query.isFetching?'animate-spin':''}/> Refresh</Button></div></div>
  <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground"><span className="size-2 rounded-full bg-emerald-500"/>{query.isFetching?'Refreshing report': 'Live API report'}<span>·</span>As of {formatDate(asOf)}<span className="ml-auto">Currency view <select value={currency} onChange={e=>setCurrency(e.target.value)} className="ml-1 rounded-md border bg-card px-2 py-1 text-foreground"><option value="ALL">All currencies</option>{totals.map(t=><option key={t.currency}>{t.currency}</option>)}</select></span></div>
  <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
   <Metric title="Assets in register" value={count.toLocaleString()} detail={`${report?.total_count??0} matching records`} icon={<Package size={17}/>} />
   <Metric title="Original acquisition cost" value={currencyCode?formatMoney(cost,currencyCode):'Multi-currency'} detail="Capitalized acquisition value" icon={<Wallet size={17}/>} />
   <Metric title="Accumulated depreciation" value={currencyCode?formatMoney(depreciation,currencyCode):'Multi-currency'} detail="Posted depreciation only" icon={<ArrowDownRight size={17}/>} />
   <Metric title="Net book value" value={currencyCode?formatMoney(nbv,currencyCode):'Multi-currency'} detail="Current carrying value" icon={<CircleDollarSign size={17}/>} />
  </div>
  {totals.length>1&&<div className="rounded-lg border border-amber-200 bg-amber-50 px-4 py-3 text-xs text-amber-800 dark:border-amber-900 dark:bg-amber-950/30 dark:text-amber-300">Financial totals are not combined across currencies. Select one currency to view monetary KPIs.</div>}
  <div className="grid gap-4 xl:grid-cols-5">
   <Card className="xl:col-span-3"><CardHeader className="flex-row items-center justify-between"><div><CardTitle>Asset composition</CardTitle><p className="mt-1 text-xs text-muted-foreground">Original cost by asset category</p></div><Badge>By category</Badge></CardHeader><CardContent><div className="grid items-center gap-4 md:grid-cols-[220px_1fr]"><div className="h-[210px]"><ResponsiveContainer width="100%" height="100%"><PieChart><Pie data={categories} dataKey="value" nameKey="name" innerRadius={62} outerRadius={88} paddingAngle={3} stroke="none">{categories.map((c,i)=><Cell key={c.name} fill={colors[i%colors.length]}/>)}</Pie><Tooltip formatter={v=>currencyCode?formatMoney(Number(v),currencyCode):Number(v).toLocaleString()}/></PieChart></ResponsiveContainer></div><div className="space-y-3">{categories.map((c,i)=><div key={c.name} className="flex items-center gap-2 text-xs"><span className="size-2.5 rounded-sm" style={{background:colors[i%colors.length]}}/><span className="min-w-0 flex-1 truncate text-muted-foreground">{c.name}</span><span className="font-medium">{currencyCode?formatMoney(c.value,currencyCode):c.value.toLocaleString()}</span></div>)}{!categories.length&&<p className="text-sm text-muted-foreground">No category data for this period.</p>}</div></div></CardContent></Card>
   <Card className="xl:col-span-2"><CardHeader><CardTitle>Portfolio health</CardTitle><p className="text-xs text-muted-foreground">Status indicators from the loaded register page</p></CardHeader><CardContent className="space-y-4">{[['Active',report?.items.filter(a=>a.status==='active').length??0,'success'],['Under maintenance',report?.items.filter(a=>a.status==='under_maintenance').length??0,'warning'],['Disposed / written off',report?.items.filter(a=>a.disposed_as_of_date).length??0,'secondary']].map(([label,value,tone])=><div key={String(label)} className="flex items-center justify-between border-b pb-3 last:border-0 last:pb-0"><span className="text-sm text-muted-foreground">{label}</span><Badge tone={tone as 'success'|'warning'|'secondary'}>{value}</Badge></div>)}<div className="flex items-center gap-2 pt-1 text-[11px] text-emerald-700 dark:text-emerald-400"><ArrowUpRight size={14}/> Branch-level access enforced server-side</div></CardContent></Card>
  </div>
  <Card><CardHeader className="flex-row items-center justify-between"><div><CardTitle>Recently listed assets</CardTitle><p className="mt-1 text-xs text-muted-foreground">Latest records from the valuation report</p></div><Button variant="outline" size="sm" onClick={()=>{const csv=[['Code','Name','Category','Branch','Status','Currency','Cost','Depreciation','NBV'],...(report?.items??[]).map(a=>[a.asset_code,a.name,a.category,a.branch,a.status,a.transaction_currency,a.original_cost,a.accumulated_depreciation,a.net_book_value])].map(row=>row.map(v=>'"'+String(v).replaceAll('"','""')+'"').join(',')).join('\n');const url=URL.createObjectURL(new Blob([csv],{type:'text/csv'}));const a=document.createElement('a');a.href=url;a.download='efam-assets.csv';a.click();URL.revokeObjectURL(url)}}><Download size={14}/> Export CSV</Button></CardHeader><CardContent><AssetTable assets={report?.items??[]} compact/></CardContent></Card>
  <p className="text-[11px] leading-relaxed text-muted-foreground">{report?.valuation_basis}</p>
 </div>
}
function Metric({title,value,detail,icon}:{title:string;value:string;detail:string;icon:ReactNode}){return <Card><CardContent className="p-5"><div className="flex items-center justify-between text-xs font-medium text-muted-foreground">{title}<span className="grid size-8 place-items-center rounded-lg bg-primary/10 text-primary">{icon}</span></div><div className="mt-3 text-2xl font-semibold tracking-tight">{value}</div><p className="mt-1 text-[11px] text-muted-foreground">{detail}</p></CardContent></Card>}
