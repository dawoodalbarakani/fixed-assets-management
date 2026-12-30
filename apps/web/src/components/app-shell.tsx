import { useState } from 'react'
import { Link, Outlet, useRouterState } from '@tanstack/react-router'
import { Activity, Archive, ArrowLeftRight, Bell, Building2, ChevronsUpDown, Command, FileChartColumn, FolderTree, LayoutDashboard, Menu, Package, PanelLeftClose, PanelLeftOpen, Search, Settings, ShieldCheck, Truck, Users, X } from 'lucide-react'
import { Button } from '@/components/ui/primitives'
import { cn } from '@/lib/utils'
import { getToken, clearToken } from '@/lib/api'

type NavItem = readonly [label: string, to: string, icon: keyof typeof icons]
type NavSection = { title: string; items: readonly NavItem[] }\nconst sections: readonly NavSection[] = [
 { title:'Workspace', items:[['Overview','/','LayoutDashboard'],['Asset register','/assets','Package'],['Categories','/categories','FolderTree'],['Locations & branches','/locations','Building2']] },
 { title:'Financials', items:[['Depreciation','/depreciation','Activity'],['Asset valuation','/reports/valuation','FileChartColumn'],['Journal integration','/accounting','ArrowLeftRight']] },
 { title:'Operations', items:[['Inventory & audits','/inventory','Archive'],['Custody','/custody','Users'],['Vendors','/vendors','Truck']] },
 { title:'Administration', items:[['Users & roles','/admin/users','ShieldCheck'],['Settings','/settings','Settings']] },
]
const icons = {LayoutDashboard,Package,FolderTree,Building2,Activity,FileChartColumn,ArrowLeftRight,Archive,Users,Truck,ShieldCheck,Settings} as const
export function AppShell(){
 const [collapsed,setCollapsed]=useState(false),[mobileOpen,setMobileOpen]=useState(false)
 const pathname=useRouterState({select:s=>s.location.pathname})
 const connected=!!getToken()
 return <div className="min-h-screen bg-background">
  {mobileOpen&&<button aria-label="Close navigation" className="fixed inset-0 z-40 bg-black/40 lg:hidden" onClick={()=>setMobileOpen(false)}/>}
  <aside className={cn('sidebar fixed inset-y-0 left-0 z-50 flex flex-col border-r bg-sidebar transition-all duration-200',collapsed?'w-[4.5rem]':'w-64',mobileOpen?'translate-x-0':'-translate-x-full lg:translate-x-0')}>
   <div className="flex h-16 items-center gap-3 border-b px-4"><div className="grid size-9 shrink-0 place-items-center rounded-lg bg-primary text-primary-foreground"><Command size={19}/></div>{!collapsed&&<div className="min-w-0"><div className="font-semibold tracking-tight">Momken <span className="text-primary">EFAM</span></div><div className="text-[10px] tracking-widest text-muted-foreground">FIXED ASSET CLOUD</div></div>}<button className="ml-auto hidden text-muted-foreground lg:block" onClick={()=>setCollapsed(!collapsed)} aria-label="Toggle sidebar">{collapsed?<PanelLeftOpen size={17}/>:<PanelLeftClose size={17}/>}</button><button className="ml-auto lg:hidden" onClick={()=>setMobileOpen(false)}><X size={18}/></button></div>
   {!collapsed&&<button className="mx-3 mt-4 flex items-center gap-3 rounded-lg border bg-background/70 p-2.5 text-left"><div className="grid size-8 place-items-center rounded-md bg-primary/10 text-sm font-semibold text-primary">M</div><div className="min-w-0 flex-1"><div className="truncate text-xs font-medium">Momken Group</div><div className="text-[10px] text-muted-foreground">Enterprise workspace</div></div><ChevronsUpDown size={15} className="text-muted-foreground"/></button>}
   <nav className="sidebar-scroll mt-5 flex-1 space-y-5 overflow-y-auto px-3 pb-4">{sections.map(section=><div key={section.title}><div className={cn('mb-2 px-2 text-[10px] font-semibold uppercase tracking-widest text-muted-foreground',collapsed&&'sr-only')}>{section.title}</div><div className="space-y-1">{section.items.map(([label,to,icon])=>{const Icon=icons[icon];const active=pathname===to||(to!=='/'&&pathname.startsWith(to));return <Link key={to} to={to} onClick={()=>setMobileOpen(false)} title={collapsed?label:undefined} className={cn('nav-link group flex h-9 items-center gap-3 rounded-md px-2.5 text-[13px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-accent-foreground',active&&'active bg-primary/10 text-primary hover:bg-primary/10 hover:text-primary',collapsed&&'justify-center px-0')}><Icon size={17} strokeWidth={1.8}/>{!collapsed&&<span className="truncate">{label}</span>}</Link>})}</div></div>)}</nav>
   <div className="border-t p-3">{!collapsed&&<div className="mb-3 rounded-lg bg-muted/60 p-3"><div className="flex items-center gap-2 text-xs font-medium"><ShieldCheck size={15} className="text-emerald-600"/> Data protected</div><p className="mt-1 text-[10px] leading-relaxed text-muted-foreground">Role and branch access enforced by the API.</p></div>}<div className={cn('flex items-center gap-2 rounded-lg p-2',collapsed&&'justify-center')}><div className="grid size-8 shrink-0 place-items-center rounded-full bg-primary/10 text-xs font-semibold text-primary">AD</div>{!collapsed&&<><div className="min-w-0 flex-1"><div className="truncate text-xs font-medium">Administrator</div><div className="text-[10px] text-muted-foreground">{connected?'API session connected':'Not connected'}</div></div><button title="Disconnect API session" onClick={()=>{clearToken();location.reload()}} className="text-muted-foreground hover:text-foreground"><Settings size={15}/></button></>}</div></div>
  </aside>
  <div className={cn('min-h-screen transition-[padding] duration-200',collapsed?'lg:pl-[4.5rem]':'lg:pl-64')}>
   <header className="sticky top-0 z-30 flex h-16 items-center gap-3 border-b bg-background/90 px-4 backdrop-blur md:px-6"><Button variant="ghost" size="icon" className="lg:hidden" onClick={()=>setMobileOpen(true)}><Menu size={18}/></Button><div className="hidden items-center gap-2 text-xs text-muted-foreground sm:flex"><span>Momken Group</span><span>/</span><span className="font-medium text-foreground">{sections.flatMap(s=>s.items).find(x=>x[1]===pathname)?.[0]??'Workspace'}</span></div><div className="ml-auto flex items-center gap-2"><Button variant="outline" size="sm" className="hidden text-muted-foreground sm:inline-flex"><Search size={14}/> Search <kbd className="ml-2 rounded border bg-muted px-1.5 py-0.5 text-[10px]">⌘ K</kbd></Button><Button variant="ghost" size="icon" aria-label="Notifications"><Bell size={17}/></Button><div className="grid size-8 place-items-center rounded-full bg-primary/10 text-xs font-semibold text-primary">AD</div></div></header>
   <main className="mx-auto w-full max-w-[1600px] p-4 md:p-6 lg:p-8"><Outlet/></main>
   <footer className="flex flex-col gap-1 border-t px-6 py-4 text-[11px] text-muted-foreground sm:flex-row sm:justify-between"><span>© 2026 Momken · Enterprise Fixed Asset Management</span><span>Financial records are subject to posting and authorization controls.</span></footer>
  </div>
 </div>
}
