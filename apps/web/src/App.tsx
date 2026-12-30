import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { Activity, ArrowDownRight, ArrowUpRight, Bell, Building2, CalendarDays, ChevronDown, CircleHelp, Command, Download, FileBarChart, LayoutDashboard, Package, Search, Settings2, ShieldCheck, Wallet, RefreshCw, AlertCircle, CheckCircle2, LockKeyhole } from 'lucide-react';
import { Cell, Pie, PieChart, ResponsiveContainer, Tooltip } from 'recharts';

type Asset = {
  id: string; asset_code: string; name: string; category: string; branch: string; status: string;
  acquisition_date: string; transaction_currency: string; original_cost: string | number;
  accumulated_depreciation: string | number; net_book_value: string | number; disposed_as_of_date: boolean;
};
type Report = { as_of_date: string; items: Asset[]; page_totals_by_currency: Array<{currency:string;asset_count:number;original_cost:string|number;accumulated_depreciation:string|number;net_book_value:string|number}>; total_count: number; limit: number; offset: number; valuation_basis: string };
const API_BASE = (import.meta.env.VITE_API_BASE_URL ?? '').replace(/\/$/, '');
const money = (value: number, currency: string) => new Intl.NumberFormat('en-US',{style:'currency',currency,maximumFractionDigits:0}).format(value);
const amount = (v: string|number) => Number(v) || 0;
const nav = [
  {label:'Overview',icon:LayoutDashboard,active:true},
  {label:'Asset register',icon:Package},
  {label:'Depreciation',icon:Activity},
  {label:'Valuation reports',icon:FileBarChart},
  {label:'Branches',icon:Building2},
];
function App() {
  const [token,setToken] = useState(sessionStorage.getItem('efam_access_token') ?? '');
  const [draftToken,setDraftToken] = useState(token);
  const [report,setReport] = useState<Report|null>(null);
  const [loading,setLoading] = useState(false);
  const [error,setError] = useState('');
  const [asOf,setAsOf] = useState(new Date().toISOString().slice(0,10));
  const [search,setSearch] = useState('');
  const [currency,setCurrency] = useState('ALL');
  const [refresh,setRefresh] = useState(0);

  useEffect(() => {
    if (!token) { setReport(null); return; }
    const controller = new AbortController();
    setLoading(true); setError('');
    const query = new URLSearchParams({as_of_date:asOf,limit:'100',offset:'0'});
    fetch(`${API_BASE}/api/v1/reports/fixed-assets?${query}`, {
      headers:{Authorization:`Bearer ${token}`,Accept:'application/json'},signal:controller.signal,
    }).then(async response => {
      if (!response.ok) {
        const body = await response.json().catch(()=>null);
        throw new Error(body?.message ?? (response.status===401 ? 'Session expired. Sign in again.' : `Report request failed (${response.status}).`));
      }
      return response.json() as Promise<Report>;
    }).then(setReport).catch(e => { if(e.name!=='AbortError') {setError(e.message);setReport(null);} })
      .finally(()=>{if(!controller.signal.aborted)setLoading(false);});
    return ()=>controller.abort();
  },[token,asOf,refresh]);

  const currencies = report?.page_totals_by_currency ?? [];
  const selectedTotals = currency==='ALL' ? currencies : currencies.filter(x=>x.currency===currency);
  const totalAssets = selectedTotals.reduce((n,x)=>n+x.asset_count,0);
  const totalCost = selectedTotals.reduce((n,x)=>n+amount(x.original_cost),0);
  const totalDep = selectedTotals.reduce((n,x)=>n+amount(x.accumulated_depreciation),0);
  const totalNBV = selectedTotals.reduce((n,x)=>n+amount(x.net_book_value),0);
  const displayCurrency = selectedTotals.length===1 ? selectedTotals[0].currency : '';
  const filtered = useMemo(()=> (report?.items??[]).filter(a=>
    (currency==='ALL'||a.transaction_currency===currency) &&
    [a.asset_code,a.name,a.category,a.branch].join(' ').toLowerCase().includes(search.toLowerCase())
  ),[report,search,currency]);
  const categoryData = useMemo(()=>{
    const groups = new Map<string,number>();
    filtered.forEach(a=>groups.set(a.category,(groups.get(a.category)??0)+amount(a.original_cost)));
    return [...groups.entries()].map(([name,value])=>({name,value})).sort((a,b)=>b.value-a.value).slice(0,6);
  },[filtered]);
  const saveToken=()=>{const next=draftToken.trim();sessionStorage.setItem('efam_access_token',next);setToken(next);};
  const signOut=()=>{sessionStorage.removeItem('efam_access_token');setToken('');setDraftToken('');setReport(null);};

  return <div className="app-shell">
    <aside className="sidebar">
      <div className="brand"><div className="brand-mark"><Command size={20}/></div><div><strong>EFAM</strong><span>ENTERPRISE ASSET CLOUD</span></div></div>
      <div className="workspace-label">WORKSPACE</div>
      <div className="workspace"><div className="workspace-icon">M</div><div><b>Momken Group</b><small>Head office · Yemen</small></div><ChevronDown size={15}/></div>
      <div className="nav-label">MANAGEMENT</div>
      <nav>{nav.map(item=><button key={item.label} className={item.active?'nav-item active':'nav-item'} onClick={()=>item.active||setError(`${item.label} module is scheduled for the next delivery phase.`)}><item.icon size={18}/><span>{item.label}</span>{item.active&&<i/>}</button>)}</nav>
      <div className="sidebar-bottom"><div className="help-card"><div className="help-icon"><CircleHelp size={17}/></div><b>Need a hand?</b><p>Explore the asset management guide.</p><button onClick={()=>setError('Documentation will be linked in the next delivery phase.')}>Open help centre <ArrowUpRight size={13}/></button></div><button className="nav-item"><Settings2 size={18}/><span>Settings</span></button><div className="profile"><div className="avatar">AD</div><div><b>Administrator</b><small>System access</small></div><ChevronDown size={15}/></div></div>
    </aside>
    <main className="main-area">
      <header className="topbar"><div className="breadcrumbs">Workspace <span>/</span> <b>Overview</b></div><div className="top-actions"><div className="secure"><ShieldCheck size={15}/> Secure workspace</div><button className="icon-button" aria-label="Notifications"><Bell size={18}/><i/></button><div className="top-avatar">AD</div></div></header>
      <div className="content">
        <section className="page-heading"><div><div className="eyebrow">EXECUTIVE VIEW <span>•</span> FIXED ASSETS</div><h1>Asset overview</h1><p>Monitor your organization's asset portfolio and financial position.</p></div><div className="heading-actions"><label className="date-control"><CalendarDays size={16}/><input type="date" value={asOf} onChange={e=>setAsOf(e.target.value)}/></label><button className="primary-button" onClick={()=>setRefresh(x=>x+1)} disabled={!token||loading}><RefreshCw size={15}/> Refresh data</button></div></section>

        {!token ? <section className="connection-panel"><div className="connection-symbol"><LockKeyhole size={23}/></div><div className="connection-copy"><h2>Connect to your EFAM workspace</h2><p>Enter a valid API access token to load branch-scoped asset valuation data. Your token is kept in this browser session only.</p><div className="token-row"><input type="password" value={draftToken} onChange={e=>setDraftToken(e.target.value)} placeholder="Paste bearer access token" onKeyDown={e=>e.key==='Enter'&&saveToken()}/><button className="primary-button" onClick={saveToken} disabled={!draftToken.trim()}>Connect workspace</button></div></div></section> :
        error ? <section className="error-panel"><AlertCircle size={19}/><div><b>Unable to load asset report</b><p>{error}</p></div><button className="secondary-button" onClick={()=>setRefresh(x=>x+1)}>Try again</button>{error.toLowerCase().includes('session')&&<button className="text-button" onClick={signOut}>Sign out</button>}</section> :
        <><div className="status-line">{loading?<><span className="spinner"/> Syncing live report…</>:<><CheckCircle2 size={14}/> Live report connected</>}<span className="status-spacer"/><span>As of {new Date(asOf+'T00:00:00').toLocaleDateString('en-GB',{day:'2-digit',month:'short',year:'numeric'})}</span><button className="text-button" onClick={signOut}>Disconnect</button></div>
        <section className="filter-row"><div className="filter-title">Portfolio snapshot</div><div className="currency-filter"><span>Currency view</span><select value={currency} onChange={e=>setCurrency(e.target.value)}><option value="ALL">All currencies</option>{currencies.map(c=><option key={c.currency} value={c.currency}>{c.currency}</option>)}</select></div></section>
        <section className="kpi-grid">
          <Kpi title="Assets in register" value={totalAssets.toLocaleString()} note={`${report?.total_count??0} total matching records`} icon={<Package size={18}/>} tone="blue"/>
          <Kpi title="Original cost" value={displayCurrency?money(totalCost,displayCurrency):'Multi-currency'} note="Acquisition value" icon={<Wallet size={18}/>} tone="violet"/>
          <Kpi title="Accumulated depreciation" value={displayCurrency?money(totalDep,displayCurrency):'Multi-currency'} note="Posted depreciation only" icon={<ArrowDownRight size={18}/>} tone="amber"/>
          <Kpi title="Net book value" value={displayCurrency?money(totalNBV,displayCurrency):'Multi-currency'} note="Current carrying value" icon={<ArrowUpRight size={18}/>} tone="green"/>
        </section>
        {currencies.length>1&&<div className="currency-note"><AlertCircle size={15}/> Amounts are not combined across currencies. Select one currency to view monetary KPIs.</div>}
        <section className="analytics-grid"><div className="panel category-panel"><div className="panel-heading"><div><h3>Asset composition</h3><p>Original cost by asset category</p></div><span className="panel-tag">BY CATEGORY</span></div>
          {categoryData.length?<><div className="chart-wrap"><ResponsiveContainer width="100%" height="100%"><PieChart><Pie data={categoryData} dataKey="value" nameKey="name" innerRadius={67} outerRadius={93} paddingAngle={3} stroke="none">{categoryData.map((_,i)=><Cell key={i} fill={['#4569e8','#8296ef','#24a78a','#efb34e','#a78bfa','#7c91a4'][i%6]}/>)}</Pie><Tooltip formatter={(v)=>displayCurrency?money(Number(v),displayCurrency):Number(v).toLocaleString()}/></PieChart></ResponsiveContainer></div><div className="legend">{categoryData.map((c,i)=><div key={c.name}><span style={{background:['#4569e8','#8296ef','#24a78a','#efb34e','#a78bfa','#7c91a4'][i%6]}}/><label>{c.name}</label><b>{displayCurrency?money(c.value,displayCurrency):c.value.toLocaleString()}</b></div>)}</div></>:<div className="empty-chart">No category data for this filter.</div>}
        </div><div className="panel health-panel"><div className="panel-heading"><div><h3>Portfolio health</h3><p>Current register indicators</p></div><span className="panel-tag">LIVE DATA</span></div><div className="health-stat"><div className="health-icon green"><CheckCircle2 size={17}/></div><div><b>{filtered.filter(a=>a.status==='active').length}</b><span>Active assets on this page</span></div></div><div className="health-stat"><div className="health-icon amber"><Activity size={17}/></div><div><b>{filtered.filter(a=>a.status==='under_maintenance').length}</b><span>Under maintenance</span></div></div><div className="health-stat"><div className="health-icon slate"><Package size={17}/></div><div><b>{filtered.filter(a=>a.disposed_as_of_date).length}</b><span>Disposed / written off</span></div></div><div className="health-foot"><ShieldCheck size={15}/> Branch-level access enforced by the API</div></div></section>
        <section className="panel register-panel"><div className="register-heading"><div><h3>Asset register</h3><p>Latest assets included in the valuation report</p></div><div className="register-tools"><div className="search-box"><Search size={15}/><input placeholder="Search assets..." value={search} onChange={e=>setSearch(e.target.value)}/></div><button className="secondary-button" onClick={()=>{const rows=[['Asset code','Asset name','Category','Branch','Status','Currency','Original cost','Accumulated depreciation','Net book value'],...filtered.map(a=>[a.asset_code,a.name,a.category,a.branch,a.status,a.transaction_currency,a.original_cost,a.accumulated_depreciation,a.net_book_value])];const csv=rows.map(r=>r.map(v=>`"${String(v).replaceAll('"','""')}"`).join(',')).join('\n');const url=URL.createObjectURL(new Blob([csv],{type:'text/csv'}));const link=document.createElement('a');link.href=url;link.download='efam-asset-register.csv';link.click();URL.revokeObjectURL(url);}}><Download size={15}/> Export</button></div></div>
          <div className="table-scroll"><table><thead><tr><th>ASSET</th><th>CATEGORY</th><th>BRANCH</th><th>STATUS</th><th>CURRENCY</th><th className="numeric">ORIGINAL COST</th><th className="numeric">NET BOOK VALUE</th></tr></thead><tbody>{filtered.map(a=><tr key={a.id}><td><div className="asset-cell"><span className="asset-avatar">{a.name.slice(0,1).toUpperCase()}</span><div><b>{a.name}</b><small>{a.asset_code}</small></div></div></td><td>{a.category}</td><td>{a.branch}</td><td><span className={`status-pill ${a.status}`}>{a.status.replaceAll('_',' ')}</span></td><td>{a.transaction_currency}</td><td className="numeric">{amount(a.original_cost).toLocaleString()}</td><td className="numeric strong">{amount(a.net_book_value).toLocaleString()}</td></tr>)}{!filtered.length&&<tr><td colSpan={7} className="empty-table">{loading?'Loading asset records…':'No assets match the current filters.'}</td></tr>}</tbody></table></div>
          <div className="table-footer"><span>Showing {filtered.length} of {report?.total_count??0} matching assets · first 100 records</span><span>Valuation basis: posted transactions</span></div>
        </section><p className="disclaimer"><ShieldCheck size={14}/>{report?.valuation_basis}</p></>}
        <footer className="page-footer"><span>© 2026 Momken · EFAM</span><span>Enterprise Fixed Asset Management <b>•</b> v0.1</span></footer>
      </div>
    </main>
  </div>;
}
function Kpi({title,value,note,icon,tone}:{title:string;value:string;note:string;icon:ReactNode;tone:string}) {
  return <div className="kpi-card"><div className="kpi-top"><span>{title}</span><div className={`kpi-icon ${tone}`}>{icon}</div></div><strong>{value}</strong><small>{note}</small></div>;
}
export default App;